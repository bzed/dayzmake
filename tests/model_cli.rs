//! `dayzmake model info`, `find` and `render`: the size, the ground, the placement and the pictures of models.
#![cfg_attr(
    unix,
    expect(
        clippy::expect_used,
        clippy::indexing_slicing,
        reason = "tests; a failure is the point"
    )
)]
// the CLI is run with unix-style environment variables and paths only
#![cfg(unix)]

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use dayzmake::api::ApiContext;
use dayzmake::api::models::load_catalogue;
use dayzmake::api::steam::Branch;
use dayzmake::commands::model::{PictureArgs, render};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, ProxyPlacement, Tagg, Vertex};
use dayzmake_core::paa::{Paa, PaaFormat};
use dayzmake_core::warning::{Warning, WarningSink};
use image::{DynamicImage, Rgba, RgbaImage};
use serde_json::Value;

#[path = "../crates/dayzmake-core/tests/support/collision_lods.rs"]
mod collision_lods;
#[path = "../crates/dayzmake-core/tests/support/house.rs"]
#[expect(clippy::unwrap_used, reason = "helpers of the tests")]
mod house;
#[path = "../crates/dayzmake-core/tests/support/house_mlod.rs"]
mod house_mlod;
#[path = "../crates/dayzmake-core/tests/support/odol_builder.rs"]
mod odol_builder;
#[path = "../crates/dayzmake-core/tests/support/mod.rs"]
mod support;

use odol_builder::{Knobs, Mesh, build_lods_with, build_mesh_with};

const GEOMETRY: f32 = 1.0e13;
const LAND_CONTACT: f32 = 2.0e15;

/// A gate: the visible mesh is x ±2.05, y ±1.18, z ±0.16 around the centre (0, 0.18, 0).
fn gate() -> Vec<u8> {
    let visual = [[-2.05, -1.18, -0.16], [2.05, 1.18, 0.16]];
    let collision = [[-2.0, -1.15, -0.1], [2.0, 1.15, 0.1]];
    let properties: &[(&str, &str)] = &[("placement", "slopelandcontact")];
    let mesh = |positions| Mesh {
        positions,
        faces: &[&[0, 1, 1]],
        properties: Some(properties),
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some([0.0, 0.18, 0.0]),
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(
        knobs,
        &[
            (1.0, mesh(&visual)),
            (GEOMETRY, mesh(&collision)),
            (LAND_CONTACT, mesh(&collision)),
        ],
    )
}

/// A cube from 0 to `size` with the zero of the author in a corner.
fn cube(size: f32) -> Vec<u8> {
    let positions = [[0.0; 3], [size; 3]];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1]],
        properties: Some(&[]),
        ..Mesh::default()
    };
    let knobs = Knobs {
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

/// A box of 1 m with a proxy of `model`, moved by (x, y, z).
fn with_proxy(model: &str, [x, y, z]: [f32; 3]) -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [9.0; 3]];
    let matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, x, y, z];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections: &[("proxy:x.001", &[2])],
        proxy: Some((matrix, 0)),
        proxy_model: Some(model),
        properties: Some(&[]),
        ..Mesh::default()
    };
    let knobs = Knobs {
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
}

const CONFIG: &str = r#"
class CfgPatches { class G_Patch { requiredAddons[] = {}; }; };
class CfgVehicles {
    class Base_Gate { scope = 0; model = "\dz\x\gate.p3d"; };
    class Land_Gate: Base_Gate { scope = 2; displayName = "$STR_GATE"; };
    class Land_Gate_Red: Land_Gate { };
    class Land_Table { scope = 2; displayName = "Table"; model = "\dz\x\table.p3d"; };
    class Land_Broken { scope = 2; model = "\dz\x\broken.p3d"; };
};
class CfgNonAIVehicles {
    class ProxySlot { model = "\dz\x\slot.p3d"; inventorySlot[] = {"Slot"}; };
    class ProxySlotB { model = "t22\b.p3d"; inventorySlot[] = {"Slot"}; };
};
"#;

const TABLE: &str = "\"Language\",\"english\"\n\"STR_GATE\",\"Gate\"\n";

struct World {
    tmp: tempfile::TempDir,
    game: PathBuf,
    cache: PathBuf,
    home: PathBuf,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().expect("tmp");
        let game = tmp.path().join("game");
        let cache = tmp.path().join("cache");
        let home = tmp.path().join("home");
        fs::create_dir_all(&home).expect("home");
        write(
            &game.join("dta/scripts.pbo"),
            &support::raw_pbo(&[("3_Game/a.c", b"class A {}\n")], &[("prefix", "scripts")]),
        );
        write(
            &game.join("Addons/config.pbo"),
            &support::raw_pbo(
                &[
                    ("config.cpp", CONFIG.as_bytes()),
                    ("stringtable.csv", TABLE.as_bytes()),
                ],
                &[("prefix", "dz\\config")],
            ),
        );
        let mut damaged = cube(1.0);
        damaged.truncate(40);
        // the table has a proxy of a chair (a fixed part) and one of a slot item
        let models: [(&str, &[u8]); 6] = [
            ("gate.p3d", &gate()),
            (
                "table.p3d",
                &with_proxy("\\dz\\x\\chair.p3d", [2.0, 0.0, 0.0]),
            ),
            ("chair.p3d", &cube(1.0)),
            ("slot.p3d", &cube(5.0)),
            ("broken.p3d", &damaged),
            ("text.p3d", b"//*int"),
        ];
        write(
            &game.join("Addons/models.pbo"),
            &support::raw_pbo(&models, &[("prefix", "dz\\x")]),
        );
        World {
            tmp,
            game,
            cache,
            home,
        }
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_dayzmake"))
            .args(args)
            .env("STEAM_ROOT", self.tmp.path().join("nosteam"))
            .env("DAYZMAKE_CACHE", &self.cache)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join("config"))
            .env("XDG_CACHE_HOME", self.home.join("cache"))
            .env("XDG_DATA_HOME", self.home.join("data"))
            .current_dir(&self.home)
            .output()
            .expect("run");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// `model <command> --dayz <game> <args>`; the call must succeed.
    fn model(&self, command: &str, args: &[&str]) -> String {
        let game = self.game.to_str().expect("utf-8");
        let mut all = vec!["model", command, "--dayz", game];
        all.extend_from_slice(args);
        let (code, out, err) = self.run(&all);
        assert_eq!(code, 0, "{out}{err}");
        out
    }

    fn json(&self, command: &str, args: &[&str]) -> Value {
        let mut all = vec!["--json"];
        all.extend_from_slice(args);
        serde_json::from_str(&self.model(command, &all)).expect("JSON")
    }

    /// A mod folder with one model `name` of `size`.
    fn mod_with(&self, folder: &str, name: &str, size: f32) -> PathBuf {
        let dir = self.tmp.path().join(folder);
        write(
            &dir.join("addons/m.pbo"),
            &support::raw_pbo(&[(name, &cube(size))], &[("prefix", "m\\x")]),
        );
        dir
    }

    /// The identity of each shape cache file, which changes when the file is written again.
    fn shape_caches(&self) -> Vec<(String, u64)> {
        use std::os::unix::fs::MetadataExt;
        let mut found: Vec<(String, u64)> = fs::read_dir(&self.cache)
            .expect("cache")
            .map(|entry| entry.expect("entry"))
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with("shapes-")
                    .then(|| (name, entry.metadata().expect("metadata").ino()))
            })
            .collect();
        found.sort();
        found
    }
}

const GATE_LAYOUT: &str = "\
Class:      Land_Gate (CfgVehicles, vanilla)
Name:       Gate
Model:      dz\\x\\gate.p3d   ODOL v56
Size:       W 4.10 (x)  H 2.36 (y)  L 0.32 (z) m
Collision:  W 4.00      H 2.30      L 0.20 m
Origin:     centred, centre (0.00, 0.18, 0.00); box from (-2.05, -1.18, -0.16) to (2.05, 1.18, 0.16)
Ground:     author's zero is 1.00 m above the lowest point
            can sink up to 1.00 m; follows the slope (placement = slopelandcontact)
To place:   world file or class name (SetPosition, spawner, .dze):
              y = ground + 0.18 puts the author's zero on the ground
              y = ground + 1.18 puts the lowest point on the ground
            model path (CreateStaticObjectUsingP3D, spawner, .dze):
              y = ground + 0.00 puts the author's zero on the ground
              y = ground + 1.00 puts the lowest point on the ground
            The model follows the slope, so these heights are accurate to some centimetres.
No doors:   the Geometry LOD has no selections Component01, Component02, ... with faces, so doors are not searched.
Animations (2):
  turn  (source door)
  vanish  (source hide)
Properties (1):
  placement  slopelandcontact
";

#[test]
fn info_prints_the_layout_of_the_design() {
    let world = World::new();
    assert_eq!(world.model("info", &["land_gate"]), GATE_LAYOUT);
}

#[test]
fn info_reads_a_loose_file_without_an_install() {
    let world = World::new();
    write(&world.home.join("sub/gate.p3d"), &gate());
    // no --dayz, and no Steam install
    let (code, out, err) = world.run(&["model", "info", "sub/gate.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.starts_with("Model:      sub/gate.p3d   ODOL v56\n"),
        "{out}"
    );
    assert!(
        out.contains("Size:       W 4.10 (x)  H 2.36 (y)  L 0.32 (z) m\n"),
        "{out}"
    );
    assert!(
        out.contains("y = ground + 0.18 puts the author's zero"),
        "{out}"
    );
    assert!(!world.cache.exists(), "a loose file builds no index");
}

#[test]
fn info_json_has_unrounded_metres_and_a_schema() {
    let world = World::new();
    let json = world.json("info", &["Land_Gate"]);
    assert_eq!(json["schema"], 1);
    let entry = &json["entries"][0];
    assert_eq!(entry["class"], "CfgVehicles/Land_Gate");
    assert_eq!(entry["model"], "dz\\x\\gate.p3d");
    assert_eq!(entry["format"], "ODOL v56");
    let width = entry["size"]["x"].as_f64().expect("x");
    assert!(
        (width - f64::from(2.05_f32 - -2.05)).abs() < 1e-6,
        "{width}"
    );
    // the shortest text of each f32
    assert_eq!(entry["center"]["y"], 0.18);
    assert_eq!(entry["box"]["min"]["y"], -1.18);
    assert_eq!(entry["ground"]["follows_slope"], true);
    assert_eq!(entry["placement"][0]["methods"][0], "world_file");
    assert_eq!(entry["error"], Value::Null);
}

#[test]
fn info_shows_with_parts_for_fixed_proxies_only() {
    let world = World::new();
    // the chair stands 2 m to the side: its far corner is at x = 3
    let out = world.model("info", &["Land_Table"]);
    assert!(
        out.contains("Size:       W 1.00 (x)  H 1.00 (y)  L 1.00 (z) m\n"),
        "{out}"
    );
    assert!(
        out.contains("With parts: W 3.00      H 1.00      L 1.00 m\n"),
        "{out}"
    );
    assert!(out.contains("Proxies (1):\n  dz\\x\\chair.p3d\n"), "{out}");
    // a slot proxy adds nothing
    write(
        &world.game.join("Addons/more.pbo"),
        &support::raw_pbo(
            &[(
                "rack.p3d",
                &with_proxy("\\dz\\x\\slot.p3d", [2.0, 0.0, 0.0]),
            )],
            &[("prefix", "dz\\y")],
        ),
    );
    let out = world.model("info", &["dz\\y\\rack.p3d"]);
    assert!(!out.contains("With parts:"), "{out}");
    assert!(
        out.contains("  dz\\x\\slot.p3d (attachment slot)\n"),
        "{out}"
    );
}

#[test]
fn a_proxy_that_is_left_out_makes_the_size_incomplete() {
    let world = World::new();
    write(
        &world.game.join("Addons/more.pbo"),
        &support::raw_pbo(
            &[(
                "rack.p3d",
                &with_proxy("\\dz\\x\\gone.p3d", [2.0, 0.0, 0.0]),
            )],
            &[("prefix", "dz\\y")],
        ),
    );
    let out = world.model("info", &["dz/y/rack"]);
    assert!(
        out.contains("With parts: not complete: 1 proxy model is not measured (-v names it)\n"),
        "{out}"
    );
    assert!(!out.contains("gone.p3d\n  Left"), "{out}");
    let out = world.model("info", &["-v", "dz/y/rack"]);
    assert!(
        out.contains("            left out: dz\\x\\gone.p3d\n"),
        "{out}"
    );
    let json = world.json("info", &["dz/y/rack"]);
    let parts = &json["entries"][0]["with_parts"];
    assert_eq!(parts["left_out"][0], "dz\\x\\gone.p3d");
    assert_eq!(parts["cut"], false);
    // what is measured: the mesh of the rack itself
    assert_eq!(parts["size"]["x"], 1.0);
}

#[test]
fn max_cuts_the_left_out_proxies_but_not_their_count() {
    let world = World::new();
    write(
        &world.game.join("Addons/more.pbo"),
        &support::raw_pbo(
            &[(
                "rack.p3d",
                &with_proxy("\\dz\\x\\gone.p3d", [2.0, 0.0, 0.0]),
            )],
            &[("prefix", "dz\\y")],
        ),
    );
    let out = world.model("info", &["-v", "--max", "0", "dz/y/rack"]);
    assert!(out.contains("1 proxy model is not measured"), "{out}");
    assert!(!out.contains("left out:"), "{out}");
    let json = world.json("info", &["--max", "0", "dz/y/rack"]);
    assert_eq!(
        json["entries"][0]["with_parts"]["left_out"],
        Value::Array(Vec::new())
    );
    assert!(json["entries"][0]["truncated"].as_u64() >= Some(2));
}

#[test]
fn info_lists_the_classes_of_a_model() {
    let world = World::new();
    let out = world.model("info", &["\\DZ\\X\\Gate.p3d"]);
    assert!(
        out.starts_with("Model:      dz\\x\\gate.p3d   ODOL v56\n"),
        "{out}"
    );
    assert!(
        out.contains(
            "Classes (3):\n  CfgVehicles/Base_Gate (vanilla, not placeable)\n  \
             CfgVehicles/Land_Gate (vanilla)\n  CfgVehicles/Land_Gate_Red (vanilla)\n"
        ),
        "{out}"
    );
    let out = world.model("info", &["--max", "1", "dz/x/gate"]);
    assert!(out.contains("Classes (3):\n  CfgVehicles/Base_Gate (vanilla, not placeable)\n  ... 2 more (raise --max)\n"), "{out}");
}

#[test]
fn info_of_an_unreadable_model_prints_the_rest() {
    let world = World::new();
    let out = world.model("info", &["Land_Broken"]);
    assert!(
        out.starts_with("Class:      Land_Broken (CfgVehicles, vanilla)\n"),
        "{out}"
    );
    assert!(out.contains("Size:       unreadable: "), "{out}");
    assert!(!out.contains("To place:"), "{out}");
    assert!(!out.contains("Collision:"), "{out}");
}

#[test]
fn info_of_an_unknown_name_suggests_find() {
    let world = World::new();
    let game = world.game.to_str().expect("utf-8");
    let (code, _, err) = world.run(&["model", "info", "--dayz", game, "Land_Nothing"]);
    assert_ne!(code, 0);
    assert!(err.contains("Land_Nothing"), "{err}");
    assert!(err.contains("dayzmake model find"), "{err}");
}

#[test]
fn find_prints_size_and_depth() {
    let world = World::new();
    assert_eq!(
        world.model("find", &["gate"]),
        "Land_Gate  \"Gate\"  4.10 x 2.36 x 0.32 m  1.00 m below zero  dz\\x\\gate.p3d  vanilla\n\
         Land_Gate_Red  \"Gate\"  4.10 x 2.36 x 0.32 m  1.00 m below zero  dz\\x\\gate.p3d  vanilla\n"
    );
    // a model without a class, and no depth for a zero at the lowest point
    assert_eq!(
        world.model("find", &["chair"]),
        "-  1.00 x 1.00 x 1.00 m  dz\\x\\chair.p3d  vanilla\n"
    );
    assert_eq!(
        world.model("find", &["--all", "base_gate"]).lines().count(),
        1
    );
    assert_eq!(world.model("find", &["nothing_like_this"]), "no results\n");
    assert_eq!(
        world.model("find", &["--max", "1", "gate"]).lines().last(),
        Some("1 more result left out (raise --max or narrow the query)")
    );
}

#[test]
fn find_says_how_many_have_no_size() {
    let world = World::new();
    let out = world.model("find", &["--min-size", "3xx", "--regex", "gate|broken"]);
    assert_eq!(
        out.lines().last(),
        Some("1 entry without a size is not checked against the size limit")
    );
    let out = world.model("find", &["broken"]);
    assert!(out.starts_with("Land_Broken  unreadable: "), "{out}");
    let json = world.json("find", &["--max-size", "x3x", "table"]);
    assert_eq!(json["schema"], 1);
    assert_eq!(json["results"][0]["size"]["y"], 1.0);
    assert_eq!(json["results"][0]["depth"], 0.0);
    assert_eq!(json["without_size"], 0);
    assert_eq!(json["left_out"], 0);
}

#[test]
fn find_rejects_bad_queries_before_it_reads_anything() {
    let world = World::new();
    let game = world.game.to_str().expect("utf-8");
    for args in [
        vec!["model", "find", "--dayz", game],
        vec!["model", "find", "--dayz", game, "--min-size", "3x2"],
        vec!["model", "find", "--dayz", game, "--regex", "("],
    ] {
        let (code, out, _) = world.run(&args);
        assert_ne!(code, 0, "{args:?} {out}");
    }
    assert!(!world.cache.exists());
    let (code, _, err) = world.run(&["model", "find", "--dayz", game, "--source", "nope", "gate"]);
    assert_ne!(code, 0);
    assert!(
        err.contains("no source \"nope\"; the sources are: vanilla"),
        "{err}"
    );
}

#[test]
fn not_models_are_named_with_v() {
    let world = World::new();
    let out = world.model("find", &["-v", "chair"]);
    assert!(
        out.contains("# models vanilla: 5 models, 1 .p3d entry that is not a model\n"),
        "{out}"
    );
    assert!(!world.model("find", &["chair"]).contains('#'));
}

#[test]
fn names_from_mods_cannot_drive_the_terminal() {
    let world = World::new();
    let dir = world.tmp.path().join("evil");
    write(
        &dir.join("addons/c.pbo"),
        &support::raw_pbo(
            &[(
                "config.cpp",
                b"class CfgPatches { class E_Patch { requiredAddons[] = {}; }; };\nclass CfgVehicles { class Evil { scope = 2; displayName = \"a\x1b[31mb\"; model = \"\\dz\\x\\chair.p3d\"; }; };\n",
            )],
            &[("prefix", "evil")],
        ),
    );
    let mods = dir.to_str().expect("utf-8");
    for command in ["find", "info"] {
        let out = world.model(command, &["-m", mods, "evil"]);
        assert!(!out.contains('\x1b'), "{out:?}");
        assert!(out.contains("a\\u{1b}[31mb"), "{out:?}");
    }
}

#[test]
fn an_unchanged_source_is_not_read_again_and_a_changed_mod_builds_alone() {
    let world = World::new();
    let one = world.mod_with("one", "one.p3d", 1.0);
    let two = world.mod_with("two", "two.p3d", 2.0);
    let mods = format!("{},{}", one.display(), two.display());
    let find = |extra: &[&str]| {
        let mut args = vec!["-m", mods.as_str()];
        args.extend_from_slice(extra);
        args.push("two");
        world.model("find", &args)
    };
    let first = find(&[]);
    assert!(first.contains("2.00 x 2.00 x 2.00 m"), "{first}");
    let before = world.shape_caches();
    assert_eq!(before.len(), 3, "{before:?}");
    assert_eq!(before[2].0, "shapes-vanilla-stable.json");
    assert_eq!(find(&[]), first);
    assert_eq!(world.shape_caches(), before);

    // another size of the PBO of one mod builds this mod only
    world.mod_with("two", "two.p3d", 3.0);
    write(
        &two.join("addons/n.pbo"),
        &support::raw_pbo(&[("other.p3d", &cube(1.0))], &[("prefix", "n\\x")]),
    );
    assert!(find(&[]).contains("3.00 x 3.00 x 3.00 m"));
    let after = world.shape_caches();
    let changed: Vec<&str> = before
        .iter()
        .zip(&after)
        .filter(|(old, new)| old != new)
        .map(|(old, _)| old.0.as_str())
        .collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].starts_with("shapes-mod-two-"), "{changed:?}");

    // --refresh builds all of them again
    find(&["--refresh"]);
    assert!(
        after
            .iter()
            .zip(world.shape_caches())
            .all(|(old, new)| old.1 != new.1)
    );
}

#[test]
fn a_damaged_cache_file_is_replaced() {
    let world = World::new();
    let first = world.model("find", &["chair"]);
    let file = world.cache.join("shapes-vanilla-stable.json");
    fs::write(&file, b"{\"format\":").expect("write");
    assert_eq!(world.model("find", &["chair"]), first);
    assert!(fs::metadata(&file).expect("metadata").len() > 100);
}

#[test]
fn a_mod_model_replaces_the_game_model() {
    let world = World::new();
    let dir = world.tmp.path().join("swap");
    write(
        &dir.join("addons/s.pbo"),
        &support::raw_pbo(&[("chair.p3d", &cube(4.0))], &[("prefix", "dz\\x")]),
    );
    let mods = dir.to_str().expect("utf-8");
    let out = world.model("info", &["-m", mods, "dz/x/chair"]);
    assert!(out.contains("W 4.00 (x)"), "{out}");
    let out = world.model("find", &["-m", mods, "--source", "swap", "chair"]);
    assert!(out.ends_with("dz\\x\\chair.p3d  swap\n"), "{out}");
}

#[test]
fn an_mlod_model_has_a_placement_line() {
    let world = World::new();
    let mlod = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mlod/small.p3d");
    fs::copy(mlod, world.home.join("small.p3d")).expect("copy");
    let (code, out, err) = world.run(&["model", "info", "small.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("Model:      small.p3d   MLOD\n"), "{out}");
    assert!(
        out.contains("Origin:     author's coordinates (MLOD stores no centre)"),
        "{out}"
    );
    assert!(out.contains("Ground:     none\n"), "{out}");
    // the box goes from y 0 to 1, so binarize.exe puts the centre at y 0.5
    assert!(
        out.contains("To place:   world file or class name (SetPosition, spawner, .dze):\n"),
        "{out}"
    );
    assert!(
        out.contains("y = ground + 0.50 puts the author's zero on the ground"),
        "{out}"
    );
    assert!(!out.contains("follows the slope"), "{out}");
    let entry = &world.json("info", &["small.p3d"])["entries"][0];
    assert_eq!(entry["center"], serde_json::Value::Null);
    assert_eq!(
        entry["binarized_center"],
        serde_json::json!({"x": 0.5, "y": 0.5, "z": 0.0})
    );
}

/// The note about the slope belongs to the heights, so an MLOD model has it too.
#[test]
fn an_mlod_model_that_follows_the_slope_says_that_the_heights_are_not_exact() {
    let world = World::new();
    let mlod = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mlod/small.p3d");
    let bytes = fs::read(mlod).expect("read");
    let mut model = P3D::read(&mut std::io::Cursor::new(bytes)).expect("read MLOD");
    // the properties of a LOD with an inactive tag do not count
    model.lods[0].taggs.retain(|tagg| tagg.active != 0);
    model.lods[0]
        .set_property("placement", "slope")
        .expect("property");
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.home.join("slope.p3d"), &bytes);
    let (code, out, err) = world.run(&["model", "info", "slope.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("The model follows the slope, so these heights are accurate"),
        "{out}"
    );
    let (code, out, err) = world.run(&["model", "info", "--json", "slope.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    let info: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(info["entries"][0]["follows_slope"], true);
}

#[test]
fn a_model_path_says_that_parts_can_be_hidden() {
    let world = World::new();
    let knobs = Knobs {
        hide: Some(odol_builder::HideAnimation::default()),
        ..Knobs::default()
    };
    let positions = [[0.0; 3], [1.0; 3], [0.0, 3.0, 0.0]];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections: &[("bone_b", &[2])],
        properties: Some(&[]),
        ..Mesh::default()
    };
    write(
        &world.home.join("h.p3d"),
        &build_lods_with(knobs, &[(1.0, mesh)]),
    );
    let (code, out, err) = world.run(&["model", "info", "h.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("H 3.00 (y)"), "{out}");
    assert!(
        out.contains("Parts:      some parts can be hidden\n"),
        "{out}"
    );
}

#[test]
fn max_cuts_the_results_and_the_lists() {
    let world = World::new();
    assert_eq!(
        world.model("find", &["--max", "0", "gate"]),
        "2 more results left out (raise --max or narrow the query)\n"
    );
    let json = world.json("info", &["--max", "1", "dz/x/gate"]);
    let entry = &json["entries"][0];
    assert_eq!(entry["classes"].as_array().expect("classes").len(), 1);
    assert!(entry["truncated"].as_u64().expect("truncated") >= 2);
}

/// One box from `min` to `max` around the centre `centre`, with `properties` and a Land Contact LOD.
fn solid(min: [f32; 3], max: [f32; 3], centre: [f32; 3], properties: &[(&str, &str)]) -> Vec<u8> {
    let positions = [min, max];
    let mesh = || Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1]],
        properties: Some(properties),
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some(centre),
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh()), (LAND_CONTACT, mesh())])
}

/// Proxies of the models `models`, moved by the offsets; `own` adds a box of 1 m.
fn rack(models: &str, offset: [f32; 3], own: bool) -> Vec<u8> {
    let positions = [[0.0; 3], [1.0; 3], [9.0; 3]];
    let [x, y, z] = offset;
    let faces: &[&[u16]] = if own {
        &[&[0, 1, 1], &[2, 2, 2]]
    } else {
        &[&[2, 2, 2]]
    };
    let mesh = Mesh {
        positions: &positions,
        faces,
        selections: &[("proxy:x.001", &[2])],
        proxy: Some(([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, x, y, z], 0)),
        proxy_model: Some(models),
        properties: Some(&[]),
        ..Mesh::default()
    };
    let knobs = Knobs {
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, mesh)])
}

impl World {
    /// The PBO `name` of the game with the prefix `dz\y`, and a config with one class for each of `classes`.
    fn add(&self, name: &str, models: &[(&str, &[u8])], classes: &[&str]) {
        let mut config = String::new();
        for class in classes {
            writeln!(
                config,
                "class CfgVehicles {{ class Land_{class} {{ scope = 2; model = \"\\dz\\y\\{class}.p3d\"; }}; }};"
            )
            .expect("a string takes it");
        }
        let mut entries = models.to_vec();
        entries.push(("config.cpp", config.as_bytes()));
        write(
            &self.game.join("Addons").join(name),
            &support::raw_pbo(&entries, &[("prefix", "dz\\y")]),
        );
    }
}

/// A tower of 1 m whose fixed part reaches 3 m below the mesh.
fn tower() -> World {
    let world = World::new();
    world.add(
        "t.pbo",
        &[(
            "tower.p3d",
            &rack("\\dz\\x\\chair.p3d", [0.0, -3.0, 0.0], true),
        )],
        &["tower"],
    );
    world
}

#[test]
fn the_whole_object_gives_the_ground_and_the_lowest_point() {
    let world = tower();
    let out = world.model("info", &["Land_tower"]);
    for line in [
        "Size:       W 1.00 (x)  H 1.00 (y)  L 1.00 (z) m\n",
        "With parts: W 1.00      H 4.00      L 1.00 m\n",
        "Ground:     author's zero is 3.00 m above the lowest point\n",
        "            a part reaches lower than the mesh\n",
        "y = ground + 3.00 puts the lowest point on the ground\n",
    ] {
        assert!(out.contains(line), "{line}: {out}");
    }
    let json = world.json("info", &["Land_tower"]);
    let ground = &json["entries"][0]["ground"];
    assert_eq!(ground["offset"], 3.0);
    assert_eq!(ground["mesh_offset"], 0.0);
}

#[test]
fn find_uses_the_size_of_the_whole_object() {
    let world = tower();
    let out = world.model("find", &["--min-size", "x3.5x", "tower"]);
    assert_eq!(
        out,
        "Land_tower  1.00 x 4.00 x 1.00 m  3.00 m below zero  dz\\y\\tower.p3d  vanilla\n"
    );
}

#[test]
fn an_object_of_parts_only_has_their_size() {
    let world = World::new();
    world.add(
        "f.pbo",
        &[(
            "fence.p3d",
            &rack("\\dz\\x\\chair.p3d", [2.0, 0.0, 0.0], false),
        )],
        &["fence"],
    );
    let out = world.model("info", &["Land_fence"]);
    assert!(out.contains("Size:       none\n"), "{out}");
    assert!(
        out.contains("With parts: W 1.00      H 1.00      L 1.00 m\n"),
        "{out}"
    );
    assert!(out.contains("Ground:     author's zero"), "{out}");
    let out = world.model("find", &["--max-size", "2x2x2", "fence"]);
    assert!(out.starts_with("Land_fence  1.00 x 1.00 x 1.00 m"), "{out}");
}

#[test]
fn an_incomplete_size_is_marked() {
    let world = World::new();
    let chain: Vec<(String, Vec<u8>)> = (1..=5)
        .map(|at| {
            let next = format!("\\dz\\y\\p{}.p3d", at + 1);
            (format!("p{at}.p3d"), rack(&next, [1.0, 0.0, 0.0], true))
        })
        .collect();
    let mut models: Vec<(&str, &[u8])> = chain
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    let first = rack("\\dz\\y\\p1.p3d", [1.0, 0.0, 0.0], true);
    models.push(("deep.p3d", &first));
    world.add("d.pbo", &models, &["deep"]);
    let out = world.model("info", &["Land_deep"]);
    assert!(
        out.contains("(not complete: a limit cut the proxies)\n"),
        "{out}"
    );
    let out = world.model("find", &["Land_deep"]);
    assert!(out.contains(" m (not complete)  "), "{out}");
    let json = world.json("find", &["Land_deep"]);
    assert_eq!(json["results"][0]["complete"], false);
    let json = world.json("find", &["chair"]);
    assert_eq!(json["results"][0]["complete"], true);
}

#[test]
fn the_slope_and_a_zero_below_the_model_are_named() {
    let world = World::new();
    // the zero of the author is 1 m below the centre, and the box is 0.5 m around the centre
    world.add(
        "w.pbo",
        &[(
            "wire.p3d",
            &solid(
                [-0.5; 3],
                [0.5; 3],
                [0.0, 1.0, 0.0],
                &[("Placement", "slope")],
            ),
        )],
        &["wire"],
    );
    let out = world.model("info", &["Land_wire"]);
    for line in [
        "Ground:     the lowest point is 0.50 m above the author's zero\n",
        "            follows the slope (placement = slope)\n",
        "y = ground - 0.50 puts the lowest point on the ground\n",
        "The model follows the slope, so these heights are accurate to some centimetres.\n",
    ] {
        assert!(out.contains(line), "{line}: {out}");
    }
    assert!(!out.contains("can sink"), "{out}");
    let json = world.json("info", &["Land_wire"]);
    let ground = &json["entries"][0]["ground"];
    assert_eq!(ground["follows_slope"], true);
    assert_eq!(ground["can_sink"], false);
    assert_eq!(ground["placement_property"], "slope");
}

#[test]
fn numbers_that_round_to_nothing_have_no_sign_and_make_one_rule() {
    let world = World::new();
    world.add(
        "n.pbo",
        &[(
            "near.p3d",
            &solid(
                [-0.001, -1.0012, 0.0],
                [1.0, 1.0, 1.0],
                [0.0, 0.001, 0.0],
                &[],
            ),
        )],
        &["near"],
    );
    let out = world.model("info", &["Land_near"]);
    assert!(out.contains("box from (0.00, -1.00, 0.00)"), "{out}");
    assert!(!out.contains("-0.00"), "{out}");
    assert!(
        out.contains("world file, class name or model path (all methods):\n"),
        "{out}"
    );
    assert_eq!(out.matches("puts the lowest point").count(), 1, "{out}");
}

#[test]
fn a_model_does_not_sink_by_nothing() {
    let world = World::new();
    world.add(
        "n.pbo",
        &[(
            "flat.p3d",
            &solid(
                [0.0, -0.003, 0.0],
                [1.0; 3],
                [0.0; 3],
                &[("class", "house")],
            ),
        )],
        &["flat"],
    );
    let out = world.model("info", &["Land_flat"]);
    assert!(!out.contains("can sink"), "{out}");
}

#[test]
fn a_loose_file_keeps_its_note_about_parts_with_max_0() {
    let world = World::new();
    write(
        &world.home.join("r.p3d"),
        &rack("\\dz\\x\\chair.p3d", [2.0, 0.0, 0.0], true),
    );
    let (code, out, err) = world.run(&["model", "info", "--max", "0", "r.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("With parts: not measured for a loose file\n"),
        "{out}"
    );
}

#[test]
fn a_bad_pbo_is_warned_about_once() {
    let world = World::new();
    write(&world.game.join("Addons/bad.pbo"), b"not a PBO at all");
    let game = world.game.to_str().expect("utf-8");
    let (code, out, err) = world.run(&["model", "find", "--dayz", game, "chair"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(err.matches("[api-bad-pbo]").count(), 1, "{err}");
}

#[test]
fn a_mod_that_replaces_the_model_of_a_game_class_is_named() {
    let world = World::new();
    let dir = world.tmp.path().join("swap");
    write(
        &dir.join("addons/s.pbo"),
        &support::raw_pbo(&[("table.p3d", &cube(4.0))], &[("prefix", "dz\\x")]),
    );
    let mods = dir.to_str().expect("utf-8");
    let out = world.model("info", &["-m", mods, "Land_Table"]);
    assert!(
        out.contains("Model:      dz\\x\\table.p3d   ODOL v56   (file from swap)\n"),
        "{out}"
    );
}

/// A model of 2 m whose one hide animation owns every face, and a class whose start state hides it.
fn kit() -> World {
    let world = World::new();
    let positions = [[0.0; 3], [2.0; 3]];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 1]],
        selections: &[("bone_b", &[0, 1])],
        properties: Some(&[]),
        ..Mesh::default()
    };
    let knobs = Knobs {
        named_hides: Some(&[("Wall", "user", 1)]),
        empty_class_damage: true,
        ..Knobs::default()
    };
    let config = "class CfgVehicles { class Land_Kit { scope = 2; model = \"\\dz\\y\\kit.p3d\"; \
                  class AnimationSources { class Wall { initPhase = 1; }; }; }; };";
    write(
        &world.game.join("Addons/kit.pbo"),
        &support::raw_pbo(
            &[
                ("kit.p3d", &build_lods_with(knobs, &[(1.0, mesh)])),
                ("config.cpp", config.as_bytes()),
            ],
            &[("prefix", "dz\\y")],
        ),
    );
    world
}

#[test]
fn a_start_state_that_hides_all_parts_is_marked() {
    let world = kit();
    let text = world.model("info", &["Land_Kit"]);
    assert!(
        text.contains("Size:       W 2.00 (x)  H 2.00 (y)  L 2.00 (z) m"),
        "{text}"
    );
    assert!(
        text.contains(
            "Parts:      the start state hides all parts; this is the size of all of them"
        ),
        "{text}"
    );
    let entry = &world.json("info", &["Land_Kit"])["entries"][0];
    assert_eq!(entry["all_parts_hidden"], true);
    let line = world.model("find", &["land_kit"]);
    assert!(
        line.contains("2.00 x 2.00 x 2.00 m (all parts hidden at start)"),
        "{line}"
    );
    let hit = &world.json("find", &["land_kit"])["results"][0];
    assert_eq!(hit["all_parts_hidden"], true);
    // a model path is the whole model, not a start state
    let entry = &world.json("info", &["dz/y/kit.p3d"])["entries"][0];
    assert_eq!(entry["all_parts_hidden"], false);
    let other = &world.json("info", &["Land_Gate"])["entries"][0];
    assert_eq!(other["all_parts_hidden"], false);
}

#[test]
fn a_mod_folder_inside_the_game_does_not_count_without_m() {
    let world = World::new();
    let before = world.json("info", &["Land_Gate"]);
    // copies of mods in the folder of a server; the first one replaces a game model
    for folder in ["@Server", "!dzsl/@Other"] {
        write(
            &world.game.join(folder).join("Addons/new.pbo"),
            &support::raw_pbo(
                &[("gate.p3d", &cube(7.0)), ("extra.p3d", &cube(1.0))],
                &[("prefix", "dz\\x")],
            ),
        );
    }
    // the folder of a map is part of the game
    write(
        &world.game.join("sakhal/addons/map.pbo"),
        &support::raw_pbo(&[("rock.p3d", &cube(1.0))], &[("prefix", "dz\\sakhal")]),
    );
    let entry = world.json("info", &["Land_Gate"]);
    assert_eq!(entry["entries"][0]["model_source"], "vanilla", "{entry}");
    assert_eq!(entry["entries"][0]["size"], before["entries"][0]["size"]);
    assert_eq!(world.model("find", &["extra"]), "no results\n");
    assert!(world.model("find", &["rock"]).contains("rock.p3d"));
}

#[test]
fn json_keeps_the_heights_that_the_text_shows_as_one() {
    let world = World::new();
    // by class name the y is 0.001, by path it is 0: the text shows both as 0.00
    world.add(
        "n.pbo",
        &[(
            "near.p3d",
            &solid(
                [-1.0, -0.001, -1.0],
                [1.0, 1.0, 1.0],
                [0.0, 0.001, 0.0],
                &[],
            ),
        )],
        &["near"],
    );
    let text = world.model("info", &["Land_near"]);
    assert!(
        text.contains("world file, class name or model path (all methods):"),
        "{text}"
    );
    assert_eq!(text.matches("puts the author's zero").count(), 1, "{text}");
    let entry = &world.json("info", &["Land_near"])["entries"][0];
    let places: Vec<(usize, f64)> = entry["placement"]
        .as_array()
        .expect("placement")
        .iter()
        .filter(|place| place["anchor"] == "author_zero")
        .map(|place| {
            (
                place["methods"].as_array().expect("methods").len(),
                place["y"].as_f64().expect("y"),
            )
        })
        .collect();
    assert_eq!(places.len(), 2, "{entry}");
    assert_eq!(places[0].0, 2);
    assert!((places[0].1 - 0.001).abs() < 1e-6, "{places:?}");
    assert_eq!(places[1].0, 1);
    assert!(places[1].1.abs() < 1e-6, "{places:?}");
}

#[test]
fn info_json_has_the_size_of_the_whole_object_too() {
    let world = tower();
    let entry = &world.json("info", &["Land_tower"])["entries"][0];
    let hit = &world.json("find", &["land_tower"])["results"][0];
    assert_eq!(entry["whole_size"], hit["size"]);
    assert_ne!(entry["whole_size"], entry["size"]);
    // a model without proxies has one size
    let gate = &world.json("info", &["Land_Gate"])["entries"][0];
    assert_eq!(gate["whole_size"], gate["size"]);
    // the parts of a loose file are not measured, so it has no size of the whole object
    let file = world.tmp.path().join("loose.p3d");
    write(&file, &with_proxy("\\dz\\x\\chair.p3d", [2.0, 0.0, 0.0]));
    let loose = &world.json("info", &[file.to_str().expect("utf-8")])["entries"][0];
    assert_eq!(loose["whole_size"], Value::Null, "{loose}");
}

// ---- model render ----

/// A model of `mesh` with its textures, and a geometry LOD of one triangle.
fn textured(knobs: Knobs, mesh: &Mesh<'_>) -> Vec<u8> {
    let geometry = Mesh {
        positions: mesh.positions,
        faces: &[&[0, 1, 2]],
        ..Mesh::default()
    };
    build_mesh_with(
        Knobs {
            empty_class_damage: true,
            ..knobs
        },
        mesh,
        &geometry,
    )
}

/// Two quads of 1 m next to each other in the xy plane, 1 m apart: the quad at x 0..1, and with `second`
/// the one at x 2..3, which is the selection `bone_b`. The first quad is the selection `camo`.
fn quads(second: bool, texture: &str, knobs: Knobs) -> Vec<u8> {
    let positions = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [3.0, 0.0, 0.0],
        [3.0, 1.0, 0.0],
    ];
    let faces: [&[u16]; 4] = [&[0, 1, 2], &[2, 1, 3], &[4, 5, 6], &[6, 5, 7]];
    let count = if second { 8 } else { 4 };
    let textures = [texture];
    let mesh = Mesh {
        positions: positions.get(..count).expect("positions"),
        faces: faces.get(..count / 2).expect("faces"),
        sections: &[(0, if second { 32 } else { 16 }, 0, 0)],
        selections: if second {
            &[("camo", &[0, 1, 2, 3]), ("bone_b", &[4, 5, 6, 7])]
        } else {
            &[("camo", &[0, 1, 2, 3])]
        },
        selection_faces: if second {
            &[("camo", &[0, 1]), ("bone_b", &[2, 3])]
        } else {
            &[("camo", &[0, 1])]
        },
        textures: Some(&textures),
        properties: Some(&[]),
        ..Mesh::default()
    };
    textured(knobs, &mesh)
}

/// The quad of [`quads`] with a proxy of `model`, 2 m to the side.
fn quad_with_proxy(model: &str) -> Vec<u8> {
    let positions = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 0.0, 0.0];
    let textures = ["\\dz\\t\\a_co.paa"];
    let mesh = Mesh {
        positions: &positions,
        faces: &[&[0, 1, 2], &[2, 1, 3], &[0, 0, 0]],
        sections: &[(0, 24, 0, 0)],
        selections: &[("proxy:x.001", &[0])],
        selection_faces: &[("proxy:x.001", &[2])],
        proxy: Some((matrix, 0)),
        proxy_model: Some(model),
        textures: Some(&textures),
        properties: Some(&[]),
        ..Mesh::default()
    };
    textured(Knobs::default(), &mesh)
}

fn paa(colour: [u8; 4]) -> Vec<u8> {
    let image = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba(colour)));
    let paa = Paa::from_dynamic_image(&image, PaaFormat::Rgba).expect("converts");
    let mut bytes = Vec::new();
    paa.write(&mut bytes).expect("writes");
    bytes
}

const SIGNS: &str = r##"
class CfgVehicles {
    class Land_Sign { scope = 2; model = "\dz\s\sign.p3d"; };
    class Land_Sign_Green: Land_Sign {
        hiddenSelections[] = {"Camo"};
        hiddenSelectionsTextures[] = {"#(argb,8,8,3)color(0,1,0,1,CO)"};
    };
    class Land_Sign_Child: Land_Sign_Green { displayName = "Child"; };
    class Land_Plate_Blue {
        scope = 2; model = "\dz\s\plate.p3d";
        hiddenSelections[] = {"camo"};
        hiddenSelectionsMaterials[] = {"\dz\s\blue.rvmat"};
    };
    class Land_Half {
        scope = 2; model = "\dz\s\half.p3d";
        class AnimationSources { class Wall { initPhase = 1; }; };
    };
    class Land_Kit {
        scope = 2; model = "\dz\s\kit.p3d";
        class AnimationSources { class Wall { initPhase = 1; }; };
    };
    class Land_Rack_Slot { scope = 2; model = "\dz\s\rack_slot.p3d"; };
    class Land_Rack_Fixed { scope = 2; model = "\dz\s\rack_fixed.p3d"; };
    class Land_Rack_Seat { scope = 2; model = "\dz\s\rack_seat.p3d"; };
    class Land_Sign_Turned: Land_Sign { reversed = 1; };
    class Land_Sign_Back: Land_Sign_Turned { reversed = 0; };
};
class CfgNonAIVehicles {
    class ProxyFlag { model = "\dz\s\flag.p3d"; inventorySlot[] = {"Flag"}; };
    class ProxyCrew_Driver: ProxyCrew { model = "\dz\s\seat.p3d"; };
};
class CfgWeapons { class Twin { scope = 2; model = "\dz\s\sign.p3d"; }; };
class CfgMagazines { class Twin { scope = 2; model = "\dz\s\plate.p3d"; }; };
"##;

impl World {
    /// Adds the signs: their models and config in one PBO, their texture in another.
    fn signs(self) -> World {
        let texture = "\\dz\\t\\a_co.paa";
        let hide = || Knobs {
            named_hides: Some(&[("Wall", "user", 1)]),
            ..Knobs::default()
        };
        // the hide animation owns every face of the kit
        let kit = {
            let positions = [
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
            ];
            let textures = [texture];
            let mesh = Mesh {
                positions: &positions,
                faces: &[&[0, 1, 2], &[2, 1, 3]],
                sections: &[(0, 16, 0, 0)],
                selections: &[("bone_b", &[0, 1, 2, 3])],
                selection_faces: &[("bone_b", &[0, 1])],
                textures: Some(&textures),
                properties: Some(&[]),
                ..Mesh::default()
            };
            textured(hide(), &mesh)
        };
        let rvmat: &[u8] =
            b"PixelShaderID=\"Normal\";\nclass Stage1 { texture=\"dz\\t\\blue_co.paa\"; };\n";
        write(
            &self.game.join("Addons/signs.pbo"),
            &support::raw_pbo(
                &[
                    ("config.cpp", SIGNS.as_bytes()),
                    ("sign.p3d", &quads(false, texture, Knobs::default())),
                    ("plate.p3d", &quads(false, "", Knobs::default())),
                    ("half.p3d", &quads(true, texture, hide())),
                    ("kit.p3d", &kit),
                    ("flag.p3d", &quads(false, texture, Knobs::default())),
                    ("rack_slot.p3d", &quad_with_proxy("\\dz\\s\\flag.p3d")),
                    ("rack_fixed.p3d", &quad_with_proxy("\\dz\\s\\sign.p3d")),
                    ("seat.p3d", &quads(false, texture, Knobs::default())),
                    ("rack_seat.p3d", &quad_with_proxy("\\dz\\s\\seat.p3d")),
                    ("blue.rvmat", rvmat),
                ],
                &[("prefix", "dz\\s")],
            ),
        );
        self.sign_texture([255, 0, 0, 255]);
        self
    }

    fn sign_texture(&self, colour: [u8; 4]) {
        write(
            &self.game.join("Addons/textures.pbo"),
            &support::raw_pbo(
                &[
                    ("a_co.paa", &paa(colour)),
                    ("blue_co.paa", &paa([0, 0, 255, 255])),
                ],
                &[("prefix", "dz\\t")],
            ),
        );
    }

    /// `model render` of `name`; the call must succeed. Returns the bytes of the target.
    fn render(&self, name: &str, args: &[&str]) -> Vec<u8> {
        let target = self.home.join("out.png");
        let mut all = vec!["-f"];
        all.extend_from_slice(args);
        all.push(name);
        all.push(target.to_str().expect("utf-8"));
        self.model("render", &all);
        fs::read(target).expect("a picture")
    }

    /// The file of the only picture in the cache.
    fn stored_picture(&self) -> PathBuf {
        let mut found = fs::read_dir(self.cache.join("pictures"))
            .expect("pictures")
            .map(|entry| entry.expect("entry").path())
            .filter(|path| path.extension().is_some_and(|x| x == "png"));
        let one = found.next().expect("a picture");
        assert_eq!(found.next(), None);
        one
    }

    /// The number of the pictures in the cache.
    fn pictures(&self) -> usize {
        fs::read_dir(self.cache.join("pictures"))
            .expect("pictures")
            .filter(|entry| {
                entry
                    .as_ref()
                    .expect("entry")
                    .path()
                    .extension()
                    .is_some_and(|x| x == "png")
            })
            .count()
    }
}

/// How many pixels of the picture are mostly red, green and blue.
fn hues(png: &[u8]) -> [usize; 3] {
    let picture = image::load_from_memory(png).expect("PNG").to_rgba8();
    let mut found = [0; 3];
    for pixel in picture.pixels() {
        let [r, g, b, _] = pixel.0.map(u32::from);
        let channels = [r, g, b];
        for (at, count) in found.iter_mut().enumerate() {
            let strong = channels[at];
            if strong > 60 && (0..3).all(|other| other == at || channels[other] * 3 < strong) {
                *count += 1;
            }
        }
    }
    found
}

#[test]
fn render_writes_a_png() {
    let world = World::new().signs();
    let png = world.render("Land_Sign", &[]);
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let picture = image::load_from_memory(&png).expect("PNG");
    assert_eq!((picture.width(), picture.height()), (1024, 1024));
    let [red, green, blue] = hues(&png);
    assert!(
        red > 1000 && green < 500 && blue < 500,
        "{red} {green} {blue}"
    );
    let small = world.render("Land_Sign", &["--view", "front", "--size", "200"]);
    let picture = image::load_from_memory(&small).expect("PNG");
    assert_eq!((picture.width(), picture.height()), (200, 200));
    for view in ["side", "top", "angled"] {
        assert_ne!(world.render("Land_Sign", &["--view", view]), png);
    }
}

#[test]
fn a_turn_shows_the_other_sides() {
    let world = World::new().signs();
    let front = |turn| world.render("Land_Sign", &["--view", "front", "--turn", turn]);
    let first = world.render("Land_Sign", &["--view", "front"]);
    for zero in ["0", "360", "-0"] {
        assert_eq!(front(zero), first, "{zero}");
    }
    let side = world.render("Land_Sign", &["--view", "side"]);
    assert_eq!(front("90"), side);
    assert_eq!(front("-270"), side);
    assert_ne!(front("180"), first);
    world.render("Land_Sign", &["--view", "angled", "--turn", "22.5"]);
}

#[test]
fn a_dark_background_is_black_behind_the_same_object() {
    let world = World::new().signs();
    let corner = |png: &[u8]| {
        let picture = image::load_from_memory(png).expect("PNG").to_rgb8();
        picture.get_pixel(0, 0).0
    };
    let first = world.render("Land_Sign", &[]);
    assert_eq!(world.render("Land_Sign", &["--background", "light"]), first);
    assert_eq!(world.pictures(), 1);
    let dark = world.render("Land_Sign", &["--background", "dark"]);
    assert_eq!(world.pictures(), 2);
    assert_eq!(corner(&first), [236, 238, 242]);
    assert_eq!(corner(&dark), [0, 0, 0]);
    assert!(hues(&dark)[0] > 1000);
}

#[test]
fn two_runs_give_the_same_bytes() {
    let world = World::new().signs();
    let first = world.render("Land_Sign", &[]);
    assert_eq!(world.pictures(), 1);
    assert_eq!(world.render("Land_Sign", &[]), first, "from the cache");
    assert_eq!(
        world.render("Land_Sign", &["--refresh"]),
        first,
        "drawn again"
    );
    assert_eq!(world.pictures(), 1);
}

#[test]
fn a_class_and_its_model_differ_in_colour() {
    let world = World::new().signs();
    let front = ["--view", "front"];
    for name in ["Land_Sign_Green", "Land_Sign_Child"] {
        let [red, green, _] = hues(&world.render(name, &front));
        assert!(green > 1000 && red == 0, "{name}: {red} {green}");
    }
    // the model path draws the model as it is
    let [red, green, _] = hues(&world.render("dz/s/sign.p3d", &front));
    assert!(red > 1000 && green == 0, "{red} {green}");
    // the material of the class, for a part without a texture
    let [_, _, blue] = hues(&world.render("Land_Plate_Blue", &front));
    assert!(blue > 1000, "{blue}");
    let [_, _, blue] = hues(&world.render("dz/s/plate.p3d", &front));
    assert!(blue < 500, "{blue}");
}

#[test]
fn a_picture_shows_the_parts_that_info_measures() {
    let world = World::new().signs();
    let front = ["--view", "front"];
    // the start state of the class hides the second quad
    let half = world.render("Land_Half", &front);
    assert_eq!(half, world.render("Land_Sign", &front));
    assert_ne!(half, world.render("dz/s/half.p3d", &front));
    // a class whose start state hides all parts shows all of them
    let kit = world.render("Land_Kit", &front);
    assert!(hues(&kit)[0] > 1000);
    assert_eq!(kit, world.render("dz/s/kit.p3d", &front));
    // an attachment slot is empty, a fixed part is drawn
    let slot = world.render("Land_Rack_Slot", &front);
    assert_eq!(slot, world.render("Land_Sign", &front));
    assert_ne!(world.render("Land_Rack_Fixed", &front), slot);
}

#[test]
fn an_existing_target_needs_force() {
    let world = World::new().signs();
    let target = world.home.join("old.png");
    fs::write(&target, b"old").expect("write");
    let game = world.game.to_str().expect("utf-8");
    let path = target.to_str().expect("utf-8");
    let (code, _, err) = world.run(&["model", "render", "--dayz", game, "Land_Sign", path]);
    assert_ne!(code, 0);
    assert!(err.contains("already exists. Use --force"), "{err}");
    assert_eq!(fs::read(&target).expect("read"), b"old");
    world.model("render", &["-f", "Land_Sign", path]);
    assert!(fs::read(&target).expect("read").starts_with(b"\x89PNG"));
    // an error leaves the old file whole
    let (code, _, _) = world.run(&["model", "render", "-f", "--dayz", game, "Land_Broken", path]);
    assert_ne!(code, 0);
    assert!(fs::read(&target).expect("read").starts_with(b"\x89PNG"));
}

#[test]
fn an_unreadable_model_is_an_error_with_its_reason() {
    let world = World::new().signs();
    let game = world.game.to_str().expect("utf-8");
    let target = world.home.join("out.png");
    let path = target.to_str().expect("utf-8");
    for (name, reason) in [
        ("Land_Broken", "broken.p3d: "),
        ("Land_Nothing", "dayzmake model find"),
        ("Twin", "CfgWeapons/Twin"),
    ] {
        let (code, _, err) = world.run(&["model", "render", "--dayz", game, name, path]);
        assert_ne!(code, 0, "{name}");
        assert!(err.contains(reason), "{name}: {err}");
        assert!(!target.exists());
    }
    // one of the two classes of the name
    world.model("render", &["CfgWeapons/Twin", path]);
}

#[test]
fn render_rejects_a_bad_view_and_size_before_it_reads_anything() {
    let world = World::new();
    let game = world.game.to_str().expect("utf-8");
    for (option, value, reason) in [
        ("--view", "back", "front, side, top or angled"),
        ("--turn", "left", "number of degrees"),
        ("--turn", "nan", "number of degrees"),
        ("--turn", "inf", "number of degrees"),
        ("--turn", "45", "multiple of 90"),
        ("--background", "black", "light or dark"),
        ("--size", "63", "64 to 4096"),
        ("--size", "4097", "64 to 4096"),
        ("--size", "big", "64 to 4096"),
    ] {
        let (code, _, err) = world.run(&[
            "model",
            "render",
            "--dayz",
            game,
            option,
            value,
            "Land_Gate",
            "out.png",
        ]);
        assert_ne!(code, 0);
        assert!(err.contains(reason), "{err}");
    }
    assert!(!world.cache.exists());
}

#[test]
fn a_picture_is_drawn_again_when_a_pbo_changes() {
    let world = World::new().signs();
    let first = world.render("Land_Sign", &[]);
    world.render("Land_Sign", &[]);
    assert_eq!(world.pictures(), 1);
    // the PBO of the texture, not the one of the model
    world.sign_texture([0, 255, 0, 255]);
    let second = world.render("Land_Sign", &[]);
    assert_ne!(first, second);
    assert!(hues(&second)[1] > 1000);
    assert_eq!(world.pictures(), 2);
}

#[test]
fn a_picture_of_a_loose_file_follows_the_file() {
    let world = World::new().signs();
    let file = world.home.join("loose.p3d");
    write(&file, &quads(false, "\\dz\\t\\a_co.paa", Knobs::default()));
    let first = world.render("loose.p3d", &["--view", "front"]);
    // the texture comes from the game
    assert!(hues(&first)[0] > 1000);
    write(&file, &quads(true, "\\dz\\t\\a_co.paa", Knobs::default()));
    assert_ne!(world.render("loose.p3d", &["--view", "front"]), first);
    assert_eq!(world.pictures(), 2);
}

#[test]
fn a_mod_texture_wins_and_a_missing_one_warns_each_time() {
    let world = World::new().signs();
    let first = world.render("Land_Sign", &["--view", "front"]);
    let dir = world.tmp.path().join("@green");
    write(
        &dir.join("addons/t.pbo"),
        &support::raw_pbo(
            &[("a_co.paa", &paa([0, 255, 0, 255]))],
            &[("prefix", "dz\\t")],
        ),
    );
    let mods = dir.to_str().expect("utf-8");
    let green = world.render("Land_Sign", &["--view", "front", "-m", mods]);
    assert_ne!(green, first);
    assert!(hues(&green)[1] > 1000);
    write(
        &world.game.join("Addons/textures.pbo"),
        &support::raw_pbo(&[("x.paa", b"")], &[("prefix", "dz\\t")]),
    );
    let game = world.game.to_str().expect("utf-8");
    let target = world.home.join("out.png");
    for _ in 0..2 {
        let (code, _, err) = world.run(&[
            "model",
            "render",
            "-f",
            "--dayz",
            game,
            "Land_Sign",
            target.to_str().expect("utf-8"),
        ]);
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("render-missing-texture"), "{err}");
    }
}

#[test]
fn the_order_of_the_mods_is_part_of_the_picture() {
    let world = World::new().signs();
    let folder = |name: &str, colour| {
        let dir = world.tmp.path().join(name);
        write(
            &dir.join("addons/t.pbo"),
            &support::raw_pbo(&[("a_co.paa", &paa(colour))], &[("prefix", "dz\\t")]),
        );
        dir.to_str().expect("utf-8").to_owned()
    };
    let green = folder("@green", [0, 255, 0, 255]);
    let blue = folder("@blue", [0, 0, 255, 255]);
    let draw = |order: String| hues(&world.render("Land_Sign", &["--view", "front", "-m", &order]));
    // the later mod wins
    let [_, first_green, first_blue] = draw(format!("{green},{blue}"));
    assert!(
        first_blue > 1000 && first_green == 0,
        "{first_green} {first_blue}"
    );
    let [_, second_green, second_blue] = draw(format!("{blue},{green}"));
    assert!(
        second_green > 1000 && second_blue == 0,
        "{second_green} {second_blue}"
    );
    assert_eq!(world.pictures(), 2);
}

#[test]
fn refresh_replaces_the_stored_picture() {
    let world = World::new().signs();
    let first = world.render("Land_Sign", &["--view", "front"]);
    let stored = world.stored_picture();
    let other = world.render("Land_Sign_Green", &["--view", "front", "--size", "128"]);
    // the other picture with its own side file: a stored pair that the cache serves
    let other_notes = fs::read_dir(world.cache.join("pictures"))
        .expect("pictures")
        .map(|entry| entry.expect("entry").path())
        .find(|path| {
            path.extension().is_some_and(|x| x == "json") && *path != stored.with_extension("json")
        })
        .expect("the notes of the other picture");
    fs::write(&stored, &other).expect("write");
    fs::copy(other_notes, stored.with_extension("json")).expect("copy");
    assert_eq!(world.render("Land_Sign", &["--view", "front"]), other);
    // the answer of the command is the drawn picture, and the cache holds it again
    assert_eq!(
        world.render("Land_Sign", &["--view", "front", "--refresh"]),
        first
    );
    assert_eq!(fs::read(&stored).expect("stored"), first);
}

#[test]
fn a_cache_that_cannot_be_created_is_a_warning() {
    let mut world = World::new().signs();
    world.cache = world.tmp.path().join("no-folder");
    fs::write(&world.cache, b"").expect("write");
    let game = world.game.to_str().expect("utf-8");
    let target = world.home.join("out.png");
    let (code, out, err) = world.run(&[
        "model",
        "render",
        "-v",
        "--dayz",
        game,
        "Land_Sign",
        target.to_str().expect("utf-8"),
    ]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        err.contains("the picture is drawn without a cache") && err.contains("api-cache"),
        "{err}"
    );
    assert!(!out.contains("# picture "), "{out}");
    assert!(
        fs::read(&target)
            .expect("a picture")
            .starts_with(b"\x89PNG")
    );
}

#[test]
fn a_picture_with_warnings_is_stored_and_warns_each_time() {
    let world = World::new().signs();
    write(
        &world.game.join("Addons/textures.pbo"),
        &support::raw_pbo(&[("x.paa", b"")], &[("prefix", "dz\\t")]),
    );
    let game = world.game.to_str().expect("utf-8");
    let target = world.home.join("out.png");
    let args = [
        "model",
        "render",
        "-f",
        "--dayz",
        game,
        "Land_Sign",
        target.to_str().expect("utf-8"),
    ];
    let (code, _, first) = world.run(&args);
    assert_eq!(code, 0, "{first}");
    assert!(first.contains("render-missing-texture"), "{first}");
    let stored = world.stored_picture();
    let written = fs::metadata(&stored)
        .expect("meta")
        .modified()
        .expect("time");
    let (code, _, second) = world.run(&args);
    assert_eq!(code, 0, "{second}");
    assert_eq!(second, first);
    assert_eq!(
        fs::metadata(&stored)
            .expect("meta")
            .modified()
            .expect("time"),
        written,
        "not drawn again"
    );
}

#[test]
fn the_answer_names_the_empty_slots() {
    let world = World::new().signs();
    let target = world.home.join("out.png");
    let path = target.to_str().expect("utf-8");
    // drawn, and then from the cache
    for _ in 0..2 {
        assert_eq!(
            world.model("render", &["-f", "Land_Rack_Slot", path]),
            "Not drawn: 1 attachment (empty slot)\n"
        );
    }
    assert_eq!(world.model("render", &["-f", "Land_Rack_Fixed", path]), "");
}

/// Calls a function for each warning, so that a test can change a file in the middle of a call.
struct OnWarning<F: FnMut(&Warning)>(F);

impl<F: FnMut(&Warning)> WarningSink for OnWarning<F> {
    fn warn(&mut self, warning: Warning) {
        (self.0)(&warning);
    }
}

/// The variable that names the game folder of a test that runs again in a child process.
const CHILD_GAME: &str = "DAYZMAKE_TEST_GAME";

/// The library reads the cache folder from the environment, so a test that calls it runs again in a child
/// process with the folders of a `World`. The parent makes the world with `setup`, checks that the child
/// passed and gets [`None`]; the child gets the context of the game folder.
fn in_child(test: &str, setup: impl FnOnce() -> World) -> Option<(PathBuf, ApiContext)> {
    if let Some(game) = std::env::var_os(CHILD_GAME) {
        let game = PathBuf::from(game);
        let ctx = ApiContext {
            branch: Branch::Stable,
            dayz: Some(game.clone()),
            mods: String::new(),
            refresh: false,
        };
        return Some((game, ctx));
    }
    let world = setup();
    let out = Command::new(std::env::current_exe().expect("the test program"))
        .args([test, "--exact", "--nocapture"])
        .env(CHILD_GAME, &world.game)
        .env("STEAM_ROOT", world.tmp.path().join("nosteam"))
        .env("DAYZMAKE_CACHE", &world.cache)
        .env("HOME", &world.home)
        .env("XDG_CONFIG_HOME", world.home.join("config"))
        .env("XDG_CACHE_HOME", world.home.join("cache"))
        .env("XDG_DATA_HOME", world.home.join("data"))
        .output()
        .expect("run");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    None
}

/// Appends a byte to the file, which changes its size.
fn grow(path: &Path) {
    use std::io::Write as _;
    fs::File::options()
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(b"x"))
        .expect("append");
}

#[test]
fn a_pbo_that_changes_during_the_load_is_seen() {
    let setup = || {
        let world = World::new().signs();
        write(&world.game.join("Addons/junk.pbo"), b"junk");
        world
    };
    let Some((game, ctx)) = in_child("a_pbo_that_changes_during_the_load_is_seen", setup) else {
        return;
    };
    let mut changed = false;
    let mut sink = OnWarning(|_: &Warning| {
        if !changed {
            changed = true;
            grow(&game.join("Addons/textures.pbo"));
        }
    });
    let loaded = load_catalogue(&ctx, "english", false, &mut Vec::new(), &mut sink).expect("load");
    assert!(changed, "no warning during the load");
    assert!(!loaded.inputs.unchanged());
}

#[test]
fn a_picture_of_a_pbo_that_changes_during_the_drawing_is_not_stored() {
    let setup = || {
        let world = World::new().signs();
        write(
            &world.game.join("Addons/gone.pbo"),
            &support::raw_pbo(
                &[("rack.p3d", &quad_with_proxy("\\dz\\g\\gone.p3d"))],
                &[("prefix", "dz\\g")],
            ),
        );
        world
    };
    let test = "a_picture_of_a_pbo_that_changes_during_the_drawing_is_not_stored";
    let Some((game, ctx)) = in_child(test, setup) else {
        return;
    };
    let draw = |change: bool| {
        let mut seen = false;
        let mut sink = OnWarning(|warning: &Warning| {
            if warning.name == Some("render-missing-proxy") {
                seen = true;
                if change {
                    grow(&game.join("Addons/signs.pbo"));
                }
            }
        });
        let picture = render(
            &ctx,
            "dz/g/rack.p3d",
            PictureArgs::default(),
            false,
            &mut sink,
        )
        .expect("a picture");
        assert!(seen, "the drawing gives a warning");
        picture.cached
    };
    assert_eq!(draw(true), None);
    // without a change the same picture is stored
    assert!(draw(false).is_some_and(|path| path.is_file()));
}

#[test]
fn a_seat_is_not_counted_and_is_not_called_a_slot() {
    let world = World::new();
    write(
        &world.game.join("Addons/seats.pbo"),
        &support::raw_pbo(
            &[(
                "config.cpp",
                br#"class CfgPatches { class S { requiredAddons[] = {}; }; };
                class CfgNonAIVehicles {
                    class ProxyCrew_Driver: ProxyCrew { model = "\dz\x\chair.p3d"; };
                };"#,
            )],
            &[("prefix", "dz\\seats")],
        ),
    );
    let out = world.model("info", &["Land_Table"]);
    assert!(!out.contains("With parts:"), "{out}");
    assert!(out.contains("  dz\\x\\chair.p3d (seat)\n"), "{out}");
    assert!(!out.contains("attachment slot"), "{out}");
    let json = world.json("info", &["Land_Table"]);
    let proxy = &json["entries"][0]["proxies"][0];
    assert_eq!(proxy["seat"], true);
    assert_eq!(proxy["slot"], false);
}

/// A box and a memory point away from the zero in x and z, with a centre that is not at the zero.
fn lopsided() -> Vec<u8> {
    let visual = [[0.5, -1.0, 1.0], [2.0, 1.0, 4.0]];
    let visual = Mesh {
        positions: &visual,
        faces: &[&[0, 1, 1]],
        properties: Some(&[]),
        ..Mesh::default()
    };
    let memory = Mesh {
        positions: &[[0.25, 0.5, 3.0]],
        selections: &[("front", &[0])],
        properties: Some(&[]),
        ..Mesh::default()
    };
    let knobs = Knobs {
        centre: Some([0.5, 0.25, -1.5]),
        empty_class_damage: true,
        ..Knobs::default()
    };
    build_lods_with(knobs, &[(1.0, visual), (1.0e15, memory)])
}

/// An MLOD model with a Memory LOD whose selection `door_axis` has the points (0.25, 0.5, 3) and
/// (0.25, 1.5, 3).
fn mlod_axis() -> Vec<u8> {
    let mut memory = LOD::new(1.0e15);
    for coords in [(0.25, 0.5, 3.0), (0.25, 1.5, 3.0)] {
        let mut point = Point::new();
        point.coords = coords;
        memory.points.push(point);
    }
    memory.taggs.push(Tagg::new(1, "door_axis", vec![1, 1]));
    let mut model = P3D::new(0x101);
    model.lods.push(memory);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

/// A binarized model with an axis in its Memory LOD: the points (0.25, 0.5, 3) and (0.25, 1.5, 3).
fn odol_axis() -> Vec<u8> {
    let visual = [[0.5, -1.0, 1.0], [2.0, 1.0, 4.0]];
    let visual = Mesh {
        positions: &visual,
        faces: &[&[0, 1, 1]],
        properties: Some(&[]),
        ..Mesh::default()
    };
    let memory = Mesh {
        positions: &[[0.25, 0.5, 3.0], [0.25, 1.5, 3.0]],
        selections: &[("door_axis", &[0, 1])],
        properties: Some(&[]),
        ..Mesh::default()
    };
    build_lods_with(
        Knobs {
            empty_class_damage: true,
            ..Knobs::default()
        },
        &[(1.0, visual), (1.0e15, memory)],
    )
}

#[test]
fn info_lists_every_point_of_a_memory_selection() {
    let world = World::new();
    let axis = "  door_axis  (0.25, 0.50, 3.00), (0.25, 1.50, 3.00)\n";
    for (file, bytes) in [("axis2.p3d", mlod_axis()), ("axis2odol.p3d", odol_axis())] {
        write(&world.home.join(file), &bytes);
        let out = world.model("info", &[file]);
        assert!(out.contains(axis), "{file}: {out}");
        let json = world.json("info", &[file]);
        let point = &json["entries"][0]["memory_points"][0];
        assert_eq!(point["name"], "door_axis", "{file}");
        // x, y and z stay the first point, for the callers that know no `points`
        assert_eq!(point["x"], 0.25, "{file}");
        assert_eq!(point["y"], 0.5, "{file}");
        assert_eq!(point["z"], 3.0, "{file}");
        let points = point["points"].as_array().expect("points");
        assert_eq!(points.len(), 2, "{file}");
        assert_eq!(points[1]["x"], 0.25, "{file}");
        assert_eq!(points[1]["y"], 1.5, "{file}");
        assert_eq!(points[1]["z"], 3.0, "{file}");
        assert_eq!(json["entries"][0]["truncated"], 0, "{file}");
    }
}

#[test]
fn max_limits_the_points_of_one_memory_selection() {
    let world = World::new();
    write(&world.home.join("axis2.p3d"), &mlod_axis());
    let out = world.model("info", &["--max", "1", "axis2.p3d"]);
    assert!(
        out.contains("  door_axis  (0.25, 0.50, 3.00) ... 1 more (raise --max)\n"),
        "{out}"
    );
    let json = world.json("info", &["--max", "1", "axis2.p3d"]);
    let entry = &json["entries"][0];
    assert_eq!(
        entry["memory_points"][0]["points"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(entry["truncated"], 1);
}

#[test]
fn a_turned_class_shows_the_axes_of_the_game() {
    let world = World::new();
    write(
        &world.game.join("Addons/turned.pbo"),
        &support::raw_pbo(
            &[
                (
                    "config.cpp",
                    br#"class CfgPatches { class T { requiredAddons[] = {}; }; };
                class CfgVehicles {
                    class Land_Turned { scope = 2; model = "\dz\turned\t.p3d"; reversed = 1; };
                    class Land_Straight { scope = 2; model = "\dz\turned\t.p3d"; };
                };"#,
                ),
                ("t.p3d", &lopsided()),
            ],
            &[("prefix", "dz\\turned")],
        ),
    );
    let note = "Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1); x and z are \
                the game's.\n            An object in the world file or placed by its model path has the axes of the \
                model.\n";
    let turned = world.json("info", &["Land_Turned"]);
    let file = world.json("info", &["dz\\turned\\t.p3d"]);
    let (turned, file) = (&turned["entries"][0], &file["entries"][0]);
    assert_eq!(turned["reversed"], true);
    assert_eq!(file["reversed"], false);
    let value =
        |entry: &Value, path: &str| entry.pointer(path).and_then(Value::as_f64).expect("number");
    for name in ["box", "collision_box"] {
        if file[name].is_null() {
            continue;
        }
        for (mine, other) in [("min", "max"), ("max", "min")] {
            for (axis, sign) in [("x", -1.0), ("y", 1.0), ("z", -1.0)] {
                let from = if sign > 0.0 { mine } else { other };
                let expected = sign * value(file, &format!("/{name}/{from}/{axis}"));
                let found = value(turned, &format!("/{name}/{mine}/{axis}"));
                assert!((found - expected).abs() < 1e-6, "{name} {mine} {axis}");
            }
        }
    }
    for path in [
        "/center/x",
        "/center/z",
        "/memory_points/0/x",
        "/memory_points/0/z",
    ] {
        assert!(
            (value(turned, path) + value(file, path)).abs() < 1e-6,
            "{path}"
        );
    }
    for path in ["/center/y", "/memory_points/0/y", "/ground/offset"] {
        assert!(
            (value(turned, path) - value(file, path)).abs() < 1e-6,
            "{path}"
        );
    }
    assert_eq!(turned["size"], file["size"]);
    assert_eq!(turned["placement"], file["placement"]);
    let out = world.model("info", &["Land_Turned"]);
    assert!(out.contains(note), "{out}");
    // the class of the same model that is not turned says nothing
    assert!(!world.model("info", &["Land_Straight"]).contains("Turned:"));
    assert!(
        !world
            .model("info", &["dz\\turned\\t.p3d"])
            .contains("Turned:")
    );
    // the search gives the same size and depth for both
    let found = world.json("find", &["land_turned"]);
    let gate = world.json("find", &["land_straight"]);
    assert_eq!(found["results"][0]["size"], gate["results"][0]["size"]);
    assert_eq!(found["results"][0]["depth"], gate["results"][0]["depth"]);
}

/// The statement of a turned class, as `model info` has it.
const TURNED_NOTE: &str = "Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1); x \
                           and z are the game's.\n            An object in the world file or placed by its model \
                           path has the axes of the model.\n";

#[test]
fn a_turned_class_turns_every_point_of_a_memory_selection() {
    let world = World::new();
    write(
        &world.game.join("Addons/axis.pbo"),
        &support::raw_pbo(
            &[
                (
                    "config.cpp",
                    br#"class CfgPatches { class T { requiredAddons[] = {}; }; };
                    class CfgVehicles {
                        class Land_Axis { scope = 2; model = "\dz\axis\a.p3d"; reversed = 1; };
                    };"#,
                ),
                ("a.p3d", &mlod_axis()),
            ],
            &[("prefix", "dz\\axis")],
        ),
    );
    // x and z have the other sign for each point of the axis
    let out = world.model("info", &["Land_Axis"]);
    assert!(
        out.contains("  door_axis  (-0.25, 0.50, -3.00), (-0.25, 1.50, -3.00)\n"),
        "{out}"
    );
    let json = world.json("info", &["Land_Axis"]);
    let points = json["entries"][0]["memory_points"][0]["points"]
        .as_array()
        .expect("points");
    assert_eq!(points.len(), 2);
    assert_eq!(points[0]["x"], -0.25);
    assert_eq!(points[1]["z"], -3.0);
}

#[test]
fn the_picture_of_a_turned_class_has_the_axes_of_the_game() {
    let world = World::new().signs();
    let front = ["--view", "front"];
    let straight = world.render("Land_Sign", &front);
    let turned = world.render("Land_Sign_Turned", &front);
    assert_ne!(turned, straight);
    assert!(hues(&turned)[0] > 1000);
    assert_eq!(world.render("Land_Sign_Back", &front), straight);
    // the model path and the file are not turned
    assert_eq!(world.render("dz/s/sign.p3d", &front), straight);
    let target = world.home.join("out.png");
    let path = target.to_str().expect("utf-8");
    assert_eq!(
        world.model("render", &["-f", "Land_Sign_Turned", path]),
        TURNED_NOTE
    );
    for name in ["Land_Sign", "Land_Sign_Back", "dz/s/sign.p3d"] {
        assert_eq!(world.model("render", &["-f", name, path]), "", "{name}");
    }
    // the same statement as that of info
    assert!(
        world
            .model("info", &["Land_Sign_Turned"])
            .contains(TURNED_NOTE)
    );
}

#[test]
fn the_seats_are_empty_and_not_called_attachments() {
    let world = World::new().signs();
    let front = ["--view", "front"];
    assert_eq!(
        world.render("Land_Rack_Seat", &front),
        world.render("Land_Sign", &front)
    );
    let target = world.home.join("out.png");
    let path = target.to_str().expect("utf-8");
    for name in ["Land_Rack_Seat", "dz/s/rack_seat.p3d"] {
        assert_eq!(world.model("render", &["-f", name, path]), "", "{name}");
    }
    let file = world.home.join("rack.p3d");
    write(&file, &quad_with_proxy("\\dz\\s\\seat.p3d"));
    assert_eq!(
        world.render("rack.p3d", &front),
        world.render("Land_Sign", &front)
    );
}

/// An MLOD model with one Geometry LOD: a box of 1 m. A healthy one has `component` and `autocenter`.
fn mlod_box(component: bool, autocenter: bool) -> Vec<u8> {
    // the corners of the sides, for faces that point in; bit 0 of a corner is x, bit 1 y, bit 2 z
    const SIDES: [[u16; 4]; 6] = [
        [2, 6, 4, 0],
        [5, 7, 3, 1],
        [4, 5, 1, 0],
        [3, 7, 6, 2],
        [1, 3, 2, 0],
        [6, 7, 5, 4],
    ];
    let mut lod = LOD::new(GEOMETRY);
    lod.points = (0..8u8)
        .map(|corner| {
            let mut point = Point::new();
            point.coords = (
                f32::from(corner & 1),
                f32::from((corner >> 1) & 1),
                f32::from((corner >> 2) & 1),
            );
            point
        })
        .collect();
    lod.face_normals.push((0.0, 0.0, 0.0));
    for side in SIDES {
        let mut face = Face::new();
        face.material = "m.rvmat".into();
        face.vertices = side
            .iter()
            .map(|&index| {
                let mut vertex = Vertex::new();
                vertex.point_index = index.into();
                vertex
            })
            .collect();
        lod.faces.push(face);
    }
    if component {
        lod.taggs.push(Tagg::new(1, "Component01", vec![1; 14]));
    }
    if autocenter {
        let mut data = b"autocenter".to_vec();
        data.resize(64, 0);
        data.push(b'0');
        data.resize(128, 0);
        lod.taggs.push(Tagg::new(1, "#Property#", data));
    }
    let mut model = P3D::new(0x101);
    model.lods.push(lod);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

const NO_COMPONENT: &str = "error: LOD 0 (Geometry): 6 faces and no selection \"Component01\", \
                            \"Component02\" and so on [model-no-component]";
const NO_AUTOCENTER: &str =
    "note: LOD 0 (Geometry): the LOD has no property \"autocenter\" [model-no-autocenter]";
/// [`mlod_box`] has a Geometry LOD only.
const NO_LOD: &str = "note: the model has no visual LOD (nothing to see) and no Memory LOD (no \
                      axes and named points) [model-no-lod]";

#[test]
fn check_prints_findings_and_ends_with_1() {
    let world = World::new();
    write(&world.home.join("box.p3d"), &mlod_box(false, true));
    let (code, out, err) = world.run(&["model", "check", "box.p3d"]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        out,
        format!("box.p3d: {NO_COMPONENT}\nchecked 1 model: 1 error, 0 warnings, 1 note\n")
    );
    assert!(err.contains("the check found 1 error"), "{err}");
}

#[test]
fn check_of_a_healthy_model_ends_with_0() {
    let world = World::new();
    write(&world.home.join("box.p3d"), &mlod_box(true, true));
    let (code, out, err) = world.run(&["model", "check", "box.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(out, "checked 1 model: 0 errors, 0 warnings, 1 note\n");
    assert!(!world.cache.exists(), "a check builds no index");
}

#[test]
fn check_searches_a_folder_in_order() {
    let world = World::new();
    let folder = world.home.join("mod");
    let faulty = mlod_box(false, true);
    for name in ["b.p3d", "A.P3D", "sub/c.p3d", "d.p3d/e.p3d", "z\u{1b}.p3d"] {
        write(&folder.join(name), &faulty);
    }
    write(&folder.join("notes.txt"), b"not a model");
    write(&folder.join("sub/odol.p3d"), &gate());
    write(&world.home.join("elsewhere/linked.p3d"), &faulty);
    symlink(world.home.join("elsewhere"), folder.join("folder_link")).expect("link");
    symlink(world.home.join("elsewhere"), folder.join("folder_link.p3d")).expect("link");
    symlink(
        world.home.join("elsewhere/linked.p3d"),
        folder.join("f.p3d"),
    )
    .expect("link");
    let (code, out, err) = world.run(&["model", "check", "mod"]);
    assert_eq!(code, 1, "{out}{err}");
    let names = [
        "mod/A.P3D",
        "mod/b.p3d",
        "mod/d.p3d/e.p3d",
        "mod/f.p3d",
        "mod/sub/c.p3d",
        "mod/z\\u{1b}.p3d",
    ];
    let mut expected = String::new();
    for name in names {
        writeln!(expected, "{name}: {NO_COMPONENT}").expect("string");
    }
    expected
        .push_str("checked 6 models: 6 errors, 0 warnings, 6 notes (1 binarized model left out)\n");
    assert_eq!(out, expected);
}

#[test]
fn check_follows_a_named_link_to_a_folder() {
    let world = World::new();
    write(&world.home.join("real/box.p3d"), &mlod_box(true, true));
    symlink("real", world.home.join("link")).expect("link");
    let (code, out, err) = world.run(&["model", "check", "link"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, "checked 1 model: 0 errors, 0 warnings, 1 note\n");
}

#[test]
fn check_of_an_empty_folder_fails() {
    let world = World::new();
    write(&world.home.join("empty/readme.txt"), b"");
    let (code, out, err) = world.run(&["model", "check", "empty"]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(out, "checked 0 models: 0 errors, 0 warnings, 0 notes\n");
    assert!(err.contains("no models to check"), "{err}");
    // only binarized models: nothing is checked
    write(&world.home.join("built/a.p3d"), &gate());
    write(&world.home.join("built/b.p3d"), b"BMTR\0\0\0\0");
    let (code, out, err) = world.run(&["model", "check", "built"]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        out,
        "checked 0 models: 0 errors, 0 warnings, 0 notes (2 binarized models left out)\n"
    );
    assert!(err.contains("no models to check"), "{err}");
}

#[test]
fn check_of_a_named_odol_fails() {
    let world = World::new();
    write(&world.home.join("gate.p3d"), &gate());
    let (code, out, err) = world.run(&["model", "check", "gate.p3d"]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        out,
        "gate.p3d: error: this is a binarized ODOL model; only MLOD models can be read\n\
         checked 0 models: 1 error, 0 warnings, 0 notes\n"
    );
}

#[test]
fn check_goes_on_after_an_unreadable_file() {
    let world = World::new();
    let folder = world.home.join("mod");
    let mut damaged = mlod_box(true, true);
    damaged.truncate(40);
    write(&folder.join("a.p3d"), &damaged);
    symlink("nowhere", folder.join("b.p3d")).expect("link");
    // not a regular file: a read of a device or a pipe could have no end
    symlink("/dev/null", folder.join("c.p3d")).expect("link");
    write(&folder.join("d.p3d"), &mlod_box(true, true));
    let locked = folder.join("locked");
    write(&locked.join("e.p3d"), &mlod_box(true, true));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod");
    // root reads the folder all the same
    let denied = fs::read_dir(&locked).is_err();
    let (code, out, err) = world.run(&["model", "check", "mod"]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("chmod");
    assert_eq!(code, 1, "{out}{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].starts_with("mod/a.p3d: error: "), "{out}");
    assert!(lines[1].starts_with("mod/b.p3d: error: "), "{out}");
    assert_eq!(lines[2], "mod/c.p3d: error: not a regular file");
    if denied {
        assert!(lines[3].starts_with("mod/locked: error: "), "{out}");
        assert_eq!(lines[4], "checked 1 model: 4 errors, 0 warnings, 1 note");
    }
}

#[test]
fn check_goes_on_after_a_missing_file() {
    let world = World::new();
    write(&world.home.join("box.p3d"), &mlod_box(false, true));
    let (code, out, err) = world.run(&["model", "check", "gone.p3d", "box.p3d"]);
    assert_eq!(code, 1, "{out}{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].starts_with("gone.p3d: error: "), "{out}");
    assert_eq!(lines[1], format!("box.p3d: {NO_COMPONENT}"));
    assert_eq!(lines[2], "checked 1 model: 2 errors, 0 warnings, 1 note");
    assert!(err.contains("the check found 2 errors"), "{err}");
}

#[test]
fn check_json_has_the_schema() {
    let world = World::new();
    write(&world.home.join("mod/box.p3d"), &mlod_box(false, false));
    write(&world.home.join("mod/odol.p3d"), &gate());
    let (code, out, err) = world.run(&["model", "check", "--json", "mod", "gone.p3d"]);
    assert_eq!(code, 1, "{out}{err}");
    let mut json: Value = serde_json::from_str(&out).expect("JSON");
    let why = json["models"][1]["error"].take();
    assert!(why.as_str().is_some_and(|why| !why.is_empty()), "{out}");
    assert_eq!(
        json,
        serde_json::json!({
            "schema": 1,
            "models": [
                {"path": "mod/box.p3d", "error": null, "findings": [
                    {"severity": "note", "code": "model-no-lod", "lod": null, "lod_name": null,
                     "message": "the model has no visual LOD (nothing to see) and no Memory LOD (no axes and named points)"},
                    {"severity": "note", "code": "model-no-autocenter", "lod": 0, "lod_name": "Geometry",
                     "message": "the LOD has no property \"autocenter\""},
                    {"severity": "error", "code": "model-no-component", "lod": 0, "lod_name": "Geometry",
                     "message": "6 faces and no selection \"Component01\", \"Component02\" and so on"},
                ]},
                {"path": "gone.p3d", "error": null, "findings": []},
            ],
            "skipped_binarized": 1,
            "errors": 2,
            "warnings": 0,
            "notes": 2,
        })
    );
    let empty = world.home.join("empty");
    fs::create_dir_all(&empty).expect("mkdir");
    let (code, out, err) = world.run(&["model", "check", "--json", "empty"]);
    assert_eq!(code, 1, "{out}{err}");
    let json: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(json["models"], serde_json::json!([]));
}

#[test]
fn notes_print_with_verbose_only() {
    let world = World::new();
    write(&world.home.join("box.p3d"), &mlod_box(true, false));
    let summary = "checked 1 model: 0 errors, 0 warnings, 2 notes\n";
    let (code, out, err) = world.run(&["model", "check", "box.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, summary);
    let (code, out, err) = world.run(&["model", "check", "-v", "box.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        out,
        format!("box.p3d: {NO_LOD}\nbox.p3d: {NO_AUTOCENTER}\n{summary}")
    );
}

#[test]
fn check_require_lod_makes_a_missing_lod_an_error() {
    let world = World::new();
    write(&world.home.join("box.p3d"), &mlod_box(true, true));
    let (code, out, err) = world.run(&[
        "model",
        "check",
        "--require-lod",
        "fire-geometry",
        "--require-lod",
        "memory",
        "box.p3d",
    ]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        out,
        "box.p3d: error: the model has no Memory LOD and no Fire Geometry LOD, which must be there \
         [model-no-lod]\nchecked 1 model: 1 error, 0 warnings, 1 note\n"
    );
    assert!(err.contains("the check found 1 error"), "{err}");
    // a wrong name is a usage error, before a model is read
    let (code, out, err) = world.run(&["model", "check", "--require-lod", "geo", "box.p3d"]);
    assert_eq!((code, out.as_str()), (1, ""), "{out}{err}");
    assert_eq!(
        err,
        "error: --require-lod must be visual, view-gunner, view-pilot, view-cargo, shadow-volume, \
         geometry, memory, land-contact, roadway, paths, hit-points, view-geometry or fire-geometry, \
         not \"geo\"\n"
    );
}

#[test]
fn check_profile_names_the_kind_of_model() {
    let world = World::new();
    write(&world.home.join("box.p3d"), &mlod_box(true, true));
    // A wrong name is a usage error, before a model is read: none.p3d does not exist.
    let (code, out, err) = world.run(&["model", "check", "--profile", "boat", "none.p3d"]);
    assert_eq!((code, out.as_str()), (1, ""), "{out}{err}");
    assert_eq!(err, "error: --profile must be vehicle, not \"boat\"\n");
    // The findings of the profile are notes, so they change no status.
    let (code, out, err) = world.run(&["model", "check", "-v", "--profile", "vehicle", "box.p3d"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("the LOD has no property \"class\" = \"vehicle\" [model-vehicle-class]"),
        "{out}"
    );
    assert!(
        out.contains(
            "no selection \"seat_driver\", \"seat_codriver\" in View Geometry or \
                      Geometry [model-vehicle-seat]"
        ),
        "{out}"
    );
}

/// [`mlod_box`] with a Fire Geometry LOD of the same box that has the selection `slot` with a
/// face, when `faces` is true, else with its points only.
fn mlod_vehicle(slot: &str, faces: bool) -> Vec<u8> {
    let mut model = P3D::read(&mut std::io::Cursor::new(mlod_box(true, true))).expect("read MLOD");
    let mut fire = model.lods[0].clone();
    fire.resolution = 7.0e15;
    let mut data = vec![0; fire.points.len() + fire.faces.len()];
    for byte in data.iter_mut().take(fire.points.len()) {
        *byte = 1;
    }
    if faces {
        for byte in data.iter_mut().skip(fire.points.len()) {
            *byte = 1;
        }
    }
    fire.taggs.push(Tagg::new(1, slot, data));
    model.lods.push(fire);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

/// A `config.cpp` with the slot `wheel_1_1`, which selects `selection`, and one vehicle that uses
/// it in its axles.
fn wheel_config(selection: &str) -> String {
    format!(
        r#"class CfgSlots {{
    class Slot_Wheel_1_1 {{
        name = "wheel_1_1";
        selection = "{selection}";
    }};
}};
class CfgVehicles {{
    class Car {{
        class SimulationModule {{
            class Axles {{
                class Front {{
                    class Left {{
                        inventorySlot = "wheel_1_1";
                    }};
                }};
            }};
        }};
    }};
}};
"#
    )
}

#[test]
fn check_reads_the_wheel_slots_of_a_config() {
    let world = World::new();
    write(
        &world.home.join("car.p3d"),
        &mlod_vehicle("wheel_1_1", true),
    );
    write(
        &world.home.join("config.cpp"),
        wheel_config("wheel_1_1").as_bytes(),
    );
    let (code, out, err) = world.run(&[
        "model",
        "check",
        "-v",
        "--profile",
        "vehicle",
        "--config",
        "config.cpp",
        "car.p3d",
    ]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("model-vehicle-wheel-slot"), "{out}");

    // The selection of the slot is in the model, but it has no face.
    write(
        &world.home.join("half.p3d"),
        &mlod_vehicle("wheel_1_1", false),
    );
    let (code, out, err) = world.run(&[
        "model",
        "check",
        "--profile",
        "vehicle",
        "--config",
        "config.cpp",
        "half.p3d",
    ]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        out,
        "half.p3d: error: no Fire Geometry selection with a face for wheel slot \"wheel_1_1\" \
         [model-vehicle-wheel-slot]\nchecked 1 model: 1 error, 0 warnings, 3 notes\n"
    );
    assert!(err.contains("the check found 1 error"), "{err}");

    // The config selects another name.
    write(
        &world.home.join("other.cpp"),
        wheel_config("wheel_2_1").as_bytes(),
    );
    let (code, out, err) = world.run(&[
        "model",
        "check",
        "--profile",
        "vehicle",
        "--config",
        "other.cpp",
        "car.p3d",
    ]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.contains("no Fire Geometry selection with a face for wheel slot \"wheel_2_1\""),
        "{out}"
    );
}

#[test]
fn check_needs_the_profile_of_a_vehicle_for_a_config() {
    let world = World::new();
    write(
        &world.home.join("car.p3d"),
        &mlod_vehicle("wheel_1_1", true),
    );
    write(
        &world.home.join("config.cpp"),
        wheel_config("wheel_1_1").as_bytes(),
    );
    let (code, out, err) = world.run(&["model", "check", "--config", "config.cpp", "car.p3d"]);
    assert_eq!((code, out.as_str()), (1, ""), "{out}{err}");
    assert_eq!(err, "error: --config needs --profile vehicle\n");
}

#[test]
fn check_with_a_config_that_does_not_parse_is_an_error() {
    let world = World::new();
    write(
        &world.home.join("car.p3d"),
        &mlod_vehicle("wheel_1_1", true),
    );
    write(&world.home.join("bad.cpp"), b"class { ;");
    let (code, out, err) = world.run(&[
        "model",
        "check",
        "--profile",
        "vehicle",
        "--config",
        "bad.cpp",
        "car.p3d",
    ]);
    assert_eq!((code, out.as_str()), (1, ""), "{out}{err}");
    assert!(err.starts_with("error: "), "{err}");
    assert!(!err.contains("panicked"), "{err}");
}

#[test]
fn check_with_warnings_only_ends_with_0() {
    let world = World::new();
    let mut model = P3D::read(&mut std::io::Cursor::new(mlod_box(true, true))).expect("read");
    let mut data = b"class".to_vec();
    data.resize(64, 0);
    data.extend_from_slice(&[b'a'; 63]);
    data.resize(128, 0);
    model.lods[0].taggs.push(Tagg::new(1, "#Property#", data));
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.home.join("box.p3d"), &bytes);
    let (code, out, err) = world.run(&["model", "check", "box.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(
        out,
        "box.p3d: warning: LOD 0 (Geometry): 1 property has a name or a value that other tools cut; \
         the first is \"class\": the value has 63 bytes [model-long-property]\nchecked 1 model: \
         0 errors, 1 warning, 1 note\n"
    );
}

/// The box of [`mlod_box`] with the point 7 moved along y by `by` metres.
fn moved_box(by: f32) -> Vec<u8> {
    let mut model = P3D::read(&mut std::io::Cursor::new(mlod_box(true, true))).expect("read MLOD");
    model.lods[0].points[7].coords.1 += by;
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

/// A world with the box `a.p3d` and `b.p3d`, which differs by a move of `by` metres.
fn two_boxes(by: f32) -> World {
    let world = World::new();
    write(&world.home.join("a.p3d"), &mlod_box(true, true));
    write(&world.home.join("b.p3d"), &moved_box(by));
    world
}

#[test]
fn diff_of_equal_models_ends_with_0() {
    let world = two_boxes(0.0);
    let (code, out, err) = world.run(&["model", "diff", "a.p3d", "b.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(out, "no differences (tolerance 0.00001)\n");
    assert!(!world.cache.exists(), "a diff builds no index");
}

#[test]
fn diff_lists_a_moved_point_and_ends_with_1() {
    let world = two_boxes(0.25);
    let (code, out, err) = world.run(&["model", "diff", "a.p3d", "b.p3d"]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        out,
        "LOD 0 (Geometry): points: 1 of 8 differ, at most 0.25 m, first 7: (1, 1, 1) != \
         (1, 1.25, 1)\n1 difference\n"
    );
    assert!(err.contains("the models differ"), "{err}");
}

#[test]
fn diff_has_a_tolerance_and_0_is_exact() {
    // one bit of 1.0
    let world = two_boxes(f32::EPSILON);
    let (code, out, _) = world.run(&["model", "diff", "a.p3d", "b.p3d"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "no differences (tolerance 0.00001)\n")
    );
    let (code, out, _) = world.run(&["model", "diff", "--tolerance", "0", "a.p3d", "b.p3d"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.ends_with("\n1 difference\n"), "{out}");
    let (code, out, _) = world.run(&["model", "diff", "--tolerance=0.5", "a.p3d", "b.p3d"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "no differences (tolerance 0.5)\n")
    );
}

#[test]
fn diff_counts_several_differences() {
    let world = two_boxes(0.25);
    write(&world.home.join("c.p3d"), &mlod_box(false, true));
    let (code, out, _) = world.run(&["model", "diff", "c.p3d", "b.p3d"]);
    assert_eq!(code, 1, "{out}");
    assert_eq!(out.lines().count(), 3, "{out}");
    assert!(out.ends_with("\n2 differences\n"), "{out}");
}

#[test]
fn diff_rejects_a_binarized_model() {
    let world = two_boxes(0.0);
    write(&world.home.join("o.p3d"), &gate());
    for models in [["o.p3d", "a.p3d"], ["a.p3d", "o.p3d"]] {
        let (code, out, err) = world.run(&["model", "diff", models[0], models[1]]);
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        assert!(
            err.contains("o.p3d: this is a binarized ODOL model; only MLOD models can be read"),
            "{err}"
        );
        assert!(!err.contains("the models differ"), "{err}");
    }
}

#[test]
fn diff_names_the_file_that_it_cannot_read() {
    let world = two_boxes(0.0);
    write(&world.home.join("bad.p3d"), b"MLOD");
    for bad in ["none.p3d", "bad.p3d", "."] {
        let (code, out, err) = world.run(&["model", "diff", "a.p3d", bad]);
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        assert!(err.contains(&format!("{bad}: ")), "{err}");
        assert!(!err.contains("the models differ"), "{err}");
    }
}

#[test]
fn diff_json() {
    let world = two_boxes(0.25);
    let (code, out, err) = world.run(&["model", "diff", "--json", "a.p3d", "b.p3d"]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(
        out,
        "{\"schema\":1,\"equal\":false,\"tolerance\":0.00001,\"differences\":[{\"what\":\"points\",\
         \"lod_a\":0,\"lod_b\":0,\"lod_name\":\"Geometry\",\"message\":\"1 of 8 differ, at most \
         0.25 m, first 7: (1, 1, 1) != (1, 1.25, 1)\"}]}\n"
    );
    let (code, out, err) = world.run(&["model", "diff", "--json", "a.p3d", "a.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let answer: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(answer["equal"], true);
    assert_eq!(answer["differences"], serde_json::json!([]));
}

#[test]
fn diff_rejects_a_negative_tolerance() {
    let world = two_boxes(0.0);
    for tolerance in ["-1", "-0.00001", "NaN", "inf", "1e39", "x", ""] {
        let option = format!("--tolerance={tolerance}");
        let (code, out, err) = world.run(&["model", "diff", &option, "a.p3d", "b.p3d"]);
        assert_eq!((code, out.as_str()), (1, ""), "{tolerance}: {err}");
        assert!(
            err.contains("--tolerance must be a number of 0 or more"),
            "{tolerance}: {err}"
        );
    }
}

/// A healthy model for edits: a visual LOD with one quad, a visual LOD with one triangle and a
/// Geometry LOD with 4 points. It has no Memory LOD.
fn editable() -> Vec<u8> {
    let lod = |resolution: f32, faces: &[&[u32]], points: u32| {
        let mut lod = LOD::new(resolution);
        for i in 0..points {
            let mut point = Point::new();
            point.coords.0 = if i % 2 == 0 { 0.0 } else { 1.0 };
            point.coords.1 = if i < 2 { 0.0 } else { 2.0 };
            point.coords.2 = 0.5;
            lod.points.push(point);
        }
        lod.face_normals.push((0.0, 0.0, -1.0));
        for corners in faces {
            let mut face = Face::new();
            face.vertices = corners
                .iter()
                .map(|&index| {
                    let mut vertex = Vertex::new();
                    vertex.point_index = index;
                    vertex
                })
                .collect();
            lod.faces.push(face);
        }
        lod
    };
    let mut model = P3D::new(0x101);
    model.lods.push(lod(1.0, &[&[0, 1, 3, 2]], 4));
    model.lods.push(lod(2.0, &[&[0, 1, 2]], 4));
    model.lods.push(lod(1.0e13, &[], 4));
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

fn read_model(path: &Path) -> P3D {
    P3D::read(&mut std::io::Cursor::new(fs::read(path).expect("read"))).expect("read MLOD")
}

/// A world with the model `a.p3d`; `edit` runs `model edit <args> a.p3d b.p3d`.
struct Edit(World);

impl Edit {
    fn new() -> Edit {
        let world = World::new();
        write(&world.home.join("a.p3d"), &editable());
        Edit(world)
    }

    /// The edit must succeed; its output and the new model.
    fn edit(&self, args: &[&str]) -> (String, P3D) {
        let mut all = vec!["model", "edit", "-f"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["a.p3d", "b.p3d"]);
        let (code, out, err) = self.0.run(&all);
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        (out, read_model(&self.0.home.join("b.p3d")))
    }

    /// The edit must fail and write nothing; the error.
    fn fail(&self, args: &[&str]) -> String {
        let mut all = vec!["model", "edit"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["a.p3d", "b.p3d"]);
        // a target of an earlier edit; there may be none
        let _ = fs::remove_file(self.0.home.join("b.p3d"));
        let (code, out, err) = self.0.run(&all);
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        assert!(!self.0.home.join("b.p3d").exists(), "{err}");
        err
    }
}

#[test]
fn edit_moves_a_model() {
    let world = Edit::new();
    let (out, model) = world.edit(&["--scale", "2", "--rotate", "y=90", "--move", "-1,0,0"]);
    assert_eq!(
        out,
        "scale: 2\nrotate: 90 degrees around y\nmove: (-1, 0, 0)\nmoved 12 points of 3 LODs\n"
    );
    for lod in &model.lods {
        // the scale, then the turn, then the move: (2 * 0.5 - 1, 4, -2 * 1)
        assert_eq!(<[f32; 3]>::from(lod.points[3].coords), [0.0, 4.0, -2.0]);
        assert_eq!(<[f32; 3]>::from(lod.points[0].coords), [0.0, 0.0, 0.0]);
        // the normal (0, 0, -1) turns to (-1, 0, 0)
        assert_eq!(lod.face_normals, [(-1.0, 0.0, 0.0)]);
    }
    assert!(!world.0.cache.exists(), "an edit builds no index");
}

#[test]
fn rotate_has_the_documented_direction() {
    let world = Edit::new();
    // y = 90 takes +z to +x
    let (out, model) = world.edit(&["--rotate", "y=90"]);
    assert_eq!(
        out,
        "rotate: 90 degrees around y\nmoved 12 points of 3 LODs\n"
    );
    assert_eq!(
        <[f32; 3]>::from(model.lods[0].points[0].coords),
        [0.5, 0.0, 0.0]
    );

    // x = 90 takes +y to +z
    let (out, model) = world.edit(&["--rotate", "x=90"]);
    assert_eq!(
        out,
        "rotate: 90 degrees around x\nmoved 12 points of 3 LODs\n"
    );
    assert_eq!(
        <[f32; 3]>::from(model.lods[0].points[3].coords),
        [1.0, -0.5, 2.0]
    );

    // z = 90 takes +x to +y
    let (out, model) = world.edit(&["--rotate", "z=90"]);
    assert_eq!(
        out,
        "rotate: 90 degrees around z\nmoved 12 points of 3 LODs\n"
    );
    assert_eq!(
        <[f32; 3]>::from(model.lods[0].points[1].coords),
        [0.0, 1.0, 0.5]
    );

    // a turn of 450 degrees is a turn of 90, and one of -90 is one of 270
    let (out, _) = world.edit(&["--rotate", "y=450"]);
    assert_eq!(
        out,
        "rotate: 90 degrees around y\nmoved 12 points of 3 LODs\n"
    );
    let (out, _) = world.edit(&["--rotate", "y=-90"]);
    assert_eq!(
        out,
        "rotate: 270 degrees around y\nmoved 12 points of 3 LODs\n"
    );

    // a full turn is no turn, also when the reduction of a tiny negative value rounds up to 360
    let original = fs::read(world.0.home.join("a.p3d")).expect("read a.p3d");
    for value in ["y=360", "y=-360", "y=-1e-20"] {
        let (out, _) = world.edit(&["--rotate", value]);
        assert_eq!(
            out, "rotate: 0 degrees around y\nmoved 12 points of 3 LODs\n",
            "{value}"
        );
        assert_eq!(
            fs::read(world.0.home.join("b.p3d")).expect("read b.p3d"),
            original,
            "{value}"
        );
    }

    // two turns of 180 degrees give the bytes of the source
    let (out, _) = world.edit(&["--rotate", "y=180", "--rotate", "y=180"]);
    assert_eq!(
        out,
        "rotate: 180 degrees around y\nrotate: 180 degrees around y\nmoved 12 points of 3 LODs\n"
    );
    assert_eq!(
        fs::read(world.0.home.join("b.p3d")).expect("read b.p3d"),
        original
    );
}

#[test]
fn edit_move_takes_the_two_forms() {
    let world = Edit::new();
    let (attached, model) = world.edit(&["--move=-1,0,0"]);
    assert_eq!(attached, "move: (-1, 0, 0)\nmoved 12 points of 3 LODs\n");
    assert_eq!(
        <[f32; 3]>::from(model.lods[0].points[0].coords),
        [-1.0, 0.0, 0.5]
    );
    let (separate, other) = world.edit(&["--move", "-1,0,0"]);
    assert_eq!(separate, attached);
    assert_eq!(other, model);
}

#[test]
fn edit_moves_the_points_of_a_selection_and_of_some_lods() {
    let world = Edit::new();
    let mut model = read_model(&world.0.home.join("a.p3d"));
    model.lods[0]
        .set_selection("two", &[2], &[], 1.0)
        .expect("selection");
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);
    let (out, model) = world.edit(&[
        "--move",
        "0,1,0",
        "--only-selection",
        "two",
        "--only-lod",
        "0",
        "--only-lod",
        "0",
    ]);
    assert_eq!(out, "move: (0, 1, 0)\nmoved 1 point of 1 LOD\n");
    assert_eq!(
        <[f32; 3]>::from(model.lods[0].points[2].coords),
        [0.0, 3.0, 0.5]
    );
    assert_eq!(
        <[f32; 3]>::from(model.lods[0].points[1].coords),
        [1.0, 0.0, 0.5]
    );
}

#[test]
fn edit_movement_refuses() {
    let world = Edit::new();
    for (args, wanted) in [
        (
            vec!["--scale", "0"],
            "--scale must be a finite number above 0, not \"0\"",
        ),
        (
            vec!["--scale", "-1"],
            "--scale must be a finite number above 0, not \"-1\"",
        ),
        (
            vec!["--scale", "nan"],
            "--scale must be a finite number above 0, not \"nan\"",
        ),
        (
            vec!["--rotate", "w=1"],
            "--rotate must be an axis x, y or z, \"=\" and a finite number of degrees, not \"w=1\"",
        ),
        (
            vec!["--rotate", "y"],
            "--rotate must be an axis x, y or z, \"=\" and a finite number of degrees, not \"y\"",
        ),
        (
            vec!["--only-lod", "9"],
            "--only-lod: the model has no LOD \"9\"",
        ),
        (
            vec!["--move", "0,0,0", "--only-lod", "9"],
            "--only-lod: the model has no LOD \"9\"",
        ),
        (
            vec!["--only-lod", "0"],
            "the movement needs --scale, --rotate or --move",
        ),
        (
            vec!["--only-selection", "one"],
            "the movement needs --scale, --rotate or --move",
        ),
        (
            vec!["--weighted"],
            "the movement needs --scale, --rotate or --move",
        ),
        (
            vec!["--move", "0,0,0", "--weighted"],
            "--weighted needs --only-selection",
        ),
        (
            vec!["--move", "0,0,0", "--only-selection", "none"],
            "the selection \"none\" is in none of the LODs of the movement",
        ),
        (
            vec!["--move", "0,0,0", "--only-selection", "#Selected#"],
            "is in none of the LODs of the movement",
        ),
        (
            vec!["--move", "x,0,0"],
            "--move must be three numbers x,y,z, not \"x,0,0\"",
        ),
    ] {
        let err = world.fail(&args);
        assert!(err.contains(wanted), "{args:?}: {err}");
    }
    // all values are checked before the first edit: an earlier edit changes nothing either
    let before = fs::read(world.0.home.join("a.p3d")).expect("read a.p3d");
    let (code, out, err) = world.0.run(&[
        "model",
        "edit",
        "-f",
        "--from-blender",
        "--scale",
        "0",
        "a.p3d",
        "a.p3d",
    ]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(err.contains("--scale"), "{err}");
    assert_eq!(
        fs::read(world.0.home.join("a.p3d")).expect("read a.p3d"),
        before
    );
}

#[test]
fn edit_from_blender_swaps_y_and_z() {
    let world = Edit::new();
    let (out, model) = world.edit(&["--from-blender"]);
    assert_eq!(out, "from-blender: converted 3 LODs\n");
    let point = model.lods[0].points[3].coords;
    assert_eq!(<[f32; 3]>::from(point), [1.0, 0.5, 2.0]);
    assert!(!world.0.cache.exists(), "an edit builds no index");
}

#[test]
fn edit_adds_and_removes_proxies() {
    let world = Edit::new();
    let (out, model) = world.edit(&["--add-proxy", "\\dz\\x\\a=b.p3=1,2,3"]);
    assert_eq!(
        out,
        "add-proxy: \"proxy:\\dz\\x\\a=b.p3.001\" at (1, 2, 3) in 2 visual LODs\n"
    );
    for lod in &model.lods[..2] {
        let proxy = lod.proxy("proxy:\\dz\\x\\a=b.p3.001").expect("proxy");
        assert_eq!(proxy.position, [1.0, 2.0, 3.0]);
        assert_eq!(
            proxy.engine_frame(),
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        );
    }
    assert_eq!(model.lods[2].proxies().len(), 0);

    // the number is free in all visual LODs, and the same in each
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");
    let mut changed = read_model(&world.0.home.join("a.p3d"));
    changed.lods[0]
        .remove_proxy("proxy:\\dz\\x\\a=b.p3.001")
        .expect("remove");
    let mut bytes = Vec::new();
    changed.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);
    let (_, model) = world.edit(&["--add-proxy", "\\dz\\x\\a=b.p3=0,0,0"]);
    assert!(model.lods[0].proxy("proxy:\\dz\\x\\a=b.p3.002").is_ok());
    assert!(model.lods[1].proxy("proxy:\\dz\\x\\a=b.p3.002").is_ok());

    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");
    let (out, model) = world.edit(&["--remove-proxy", "proxy:\\dz\\x\\a=b.p3.001"]);
    assert_eq!(
        out,
        "remove-proxy: \"proxy:\\dz\\x\\a=b.p3.001\" removed from LOD 1 (Resolution 2)\n"
    );
    assert_eq!(model.lods[0].proxies().len(), 1);
    assert_eq!(model.lods[1].proxies().len(), 1);

    let err = world.fail(&["--remove-proxy", "proxy:none.001"]);
    assert!(
        err.contains("no LOD has the proxy \"proxy:none.001\""),
        "{err}"
    );
}

#[test]
fn edit_add_proxy_needs_a_visual_lod() {
    let world = Edit::new();
    let mut model = read_model(&world.0.home.join("a.p3d"));
    model.lods.drain(..2);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);
    let err = world.fail(&["--add-proxy", "x=0,0,0"]);
    assert!(err.contains("the model has no visual LOD"), "{err}");
}

#[test]
fn edit_add_proxy_refuses_a_model_that_starts_with_proxy() {
    let world = Edit::new();
    let err = world.fail(&["--add-proxy", "Proxy:x=0,0,0"]);
    assert!(err.contains("without \"proxy:\""), "{err}");
}

/// The engine frame must be the wanted one, within 1e-5.
fn assert_frame(got: [[f32; 3]; 3], want: [[f32; 3]; 3]) {
    for (row, wanted) in got.iter().zip(want) {
        for (value, other) in row.iter().zip(wanted) {
            assert!((value - other).abs() < 1e-5, "{got:?} {want:?}");
        }
    }
}

/// The engine frame of a proxy that looks to +z and stands up.
const UPRIGHT: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The engine frame of a proxy that looks to +x and stands up.
const LOOKING_RIGHT: [[f32; 3]; 3] = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];

#[test]
fn edit_moves_and_turns_a_proxy() {
    let world = Edit::new();
    // forward is +x and up is +y: the proxy looks to the right of the model
    let (out, model) = world.edit(&["--add-proxy", "\\x\\lamp=0,1,0;1,0,0;0,1,0"]);
    assert_eq!(
        out,
        "add-proxy: \"proxy:\\x\\lamp.001\" at (0, 1, 0) forward (1, 0, 0), up (0, 1, 0) in 2 \
         visual LODs\n"
    );
    for lod in &model.lods[..2] {
        let proxy = lod.proxy("proxy:\\x\\lamp.001").expect("proxy");
        assert_eq!(proxy.position, [0.0, 1.0, 0.0]);
        assert_frame(proxy.engine_frame(), LOOKING_RIGHT);
    }
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");

    // a move keeps the frame and the size
    let (out, model) = world.edit(&["--move-proxy", "proxy:\\x\\lamp.001=1,2,3"]);
    assert_eq!(
        out,
        "move-proxy: \"proxy:\\x\\lamp.001\" at (1, 2, 3) in LOD 0 (Resolution 1), LOD 1 \
         (Resolution 2)\n"
    );
    for lod in &model.lods[..2] {
        let proxy = lod.proxy("proxy:\\x\\lamp.001").expect("proxy");
        assert_eq!(proxy.selection, "proxy:\\x\\lamp.001");
        assert_eq!(proxy.position, [1.0, 2.0, 3.0]);
        assert_frame(proxy.engine_frame(), LOOKING_RIGHT);
        assert!((proxy.size - 0.001).abs() < 1e-5, "{}", proxy.size);
    }
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");

    // a turn keeps the position and the size
    let (out, model) = world.edit(&["--turn-proxy", "proxy:\\x\\lamp.001=0,0,1;0,1,0"]);
    assert_eq!(
        out,
        "turn-proxy: \"proxy:\\x\\lamp.001\" forward (0, 0, 1), up (0, 1, 0) in LOD 0 (Resolution \
         1), LOD 1 (Resolution 2)\n"
    );
    for lod in &model.lods[..2] {
        let proxy = lod.proxy("proxy:\\x\\lamp.001").expect("proxy");
        assert_eq!(proxy.position, [1.0, 2.0, 3.0]);
        assert_frame(proxy.engine_frame(), UPRIGHT);
        assert!((proxy.size - 0.001).abs() < 1e-5, "{}", proxy.size);
    }
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");

    // both in one call: the move runs first, and the turn then sets the axes
    let (out, model) = world.edit(&[
        "--move-proxy",
        "proxy:\\x\\lamp.001=4,5,6",
        "--turn-proxy",
        "proxy:\\x\\lamp.001=1,0,0;0,1,0",
    ]);
    assert_eq!(
        out,
        "move-proxy: \"proxy:\\x\\lamp.001\" at (4, 5, 6) in LOD 0 (Resolution 1), LOD 1 \
         (Resolution 2)\n\
         turn-proxy: \"proxy:\\x\\lamp.001\" forward (1, 0, 0), up (0, 1, 0) in LOD 0 (Resolution \
         1), LOD 1 (Resolution 2)\n"
    );
    let proxy = model.lods[1].proxy("proxy:\\x\\lamp.001").expect("proxy");
    assert_eq!(proxy.position, [4.0, 5.0, 6.0]);
    assert_frame(proxy.engine_frame(), LOOKING_RIGHT);
}

#[test]
fn edit_move_proxy_needs_a_turn_for_an_ambiguous_triangle() {
    let world = Edit::new();
    let mut model = read_model(&world.0.home.join("a.p3d"));
    model.lods[0]
        .add_proxy("x", 1, &ProxyPlacement::at([0.0; 3]))
        .expect("add");
    // the legs to +y and +z have the same length: the two smaller angles are equal
    let first = model.lods[0].points.len() - 3;
    let corners = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for (point, corner) in model.lods[0].points[first..].iter_mut().zip(corners) {
        point.coords = corner.into();
    }
    let proxy = model.lods[0].proxy("proxy:x.001").expect("proxy");
    assert!(proxy.ambiguous);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);

    let err = world.fail(&["--move-proxy", "proxy:x.001=1,2,3"]);
    assert!(
        err.contains("the triangle gives no clear axes; use --turn-proxy too"),
        "{err}"
    );
    assert!(err.contains("--move-proxy"), "{err}");

    // the same call with a turn of the same name gives the axes
    let (out, model) = world.edit(&[
        "--move-proxy",
        "proxy:x.001=1,2,3",
        "--turn-proxy",
        "proxy:x.001=0,0,1;0,1,0",
    ]);
    assert_eq!(
        out,
        "move-proxy: \"proxy:x.001\" at (1, 2, 3) in LOD 0 (Resolution 1)\n\
         turn-proxy: \"proxy:x.001\" forward (0, 0, 1), up (0, 1, 0) in LOD 0 (Resolution 1)\n"
    );
    let proxy = model.lods[0].proxy("proxy:x.001").expect("proxy");
    assert_eq!(proxy.position, [1.0, 2.0, 3.0]);
    assert_frame(proxy.engine_frame(), UPRIGHT);
}

#[test]
fn edit_turn_proxy_keeps_the_place_and_size_of_each_lod() {
    let world = Edit::new();
    let mut model = read_model(&world.0.home.join("a.p3d"));
    // the same name in both visual LODs, at different places and with different sizes
    for (index, placement) in [
        (0, ProxyPlacement::at([0.0, 1.0, 0.0])),
        (1, ProxyPlacement::at([3.0, 0.0, 2.0]).with_size(0.5)),
    ] {
        model.lods[index]
            .add_proxy("x", 1, &placement)
            .expect("add");
    }
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);

    let (out, model) = world.edit(&["--turn-proxy", "proxy:x.001=0,0,1;0,1,0"]);
    assert_eq!(
        out,
        "turn-proxy: \"proxy:x.001\" forward (0, 0, 1), up (0, 1, 0) in LOD 0 (Resolution 1), LOD \
         1 (Resolution 2)\n"
    );
    for (index, position, size) in [(0, [0.0, 1.0, 0.0], 0.001), (1, [3.0, 0.0, 2.0], 0.5)] {
        let proxy = model.lods[index].proxy("proxy:x.001").expect("proxy");
        assert_eq!(proxy.position, position, "LOD {index}");
        assert!(
            (proxy.size - size).abs() < 1e-5,
            "LOD {index}: {}",
            proxy.size
        );
        assert_frame(proxy.engine_frame(), UPRIGHT);
    }
}

#[test]
fn edit_proxy_edits_refuse_a_bad_value() {
    let world = Edit::new();
    for (args, wanted) in [
        (
            vec!["--move-proxy", "proxy:x.001=1,2"],
            "--move-proxy must be a name, \"=\" and three numbers x,y,z",
        ),
        (
            vec!["--turn-proxy", "proxy:x.001=1,2,3"],
            "--turn-proxy must be a name, \"=\" and two directions fx,fy,fz;ux,uy,uz",
        ),
        (
            vec!["--turn-proxy", "proxy:x.001=1,2,3;4,5,6;7,8,9"],
            "--turn-proxy must be a name, \"=\" and two directions fx,fy,fz;ux,uy,uz",
        ),
        (
            vec!["--turn-proxy", "proxy:x.001=0,0,0;0,1,0"],
            "the forward direction has no length",
        ),
        (
            vec!["--turn-proxy", "proxy:x.001=0,0,1;0,0,1"],
            "it must be from 0.1 to 179.9",
        ),
        (
            vec!["--turn-proxy", "proxy:x.001=0,0,1;0,0,-1"],
            "it must be from 0.1 to 179.9",
        ),
        (
            vec!["--add-proxy", "x=0,0,0;1,0,0"],
            "--add-proxy must be a name, \"=\" and a position x,y,z",
        ),
        (
            vec!["--add-proxy", "x=0,0,0;1,0,0;0,1,0;0,0,1"],
            "--add-proxy must be a name, \"=\" and a position x,y,z",
        ),
        (
            vec!["--add-proxy", "x=0,0,0;0,0,1;0,0,1"],
            "it must be from 0.1 to 179.9",
        ),
        (
            vec!["--move-proxy", "proxy:none.001=1,2,3"],
            "--move-proxy: no LOD has the proxy \"proxy:none.001\"",
        ),
        (
            vec!["--turn-proxy", "proxy:none.001=0,0,1;0,1,0"],
            "--turn-proxy: no LOD has the proxy \"proxy:none.001\"",
        ),
    ] {
        let err = world.fail(&args);
        assert!(err.contains(wanted), "{args:?}: {err}");
    }
}

#[test]
fn edit_makes_the_visual_lods_double_sided() {
    let world = Edit::new();
    let (out, model) = world.edit(&["--double-sided"]);
    assert_eq!(out, "double-sided: 2 faces added in 2 visual LODs\n");
    assert_eq!(model.lods[0].faces.len(), 2);
    assert_eq!(model.lods[1].faces.len(), 2);
    assert_eq!(model.lods[2].faces.len(), 0);
}

#[test]
fn edit_triangulates_all_lods() {
    let world = Edit::new();
    let (out, model) = world.edit(&["--triangulate"]);
    assert_eq!(out, "triangulate: 1 quad split in 1 LOD\n");
    assert_eq!(model.lods[0].faces.len(), 2);
}

#[test]
fn edit_sets_the_mass_of_the_geometry_lod_only() {
    let world = Edit::new();
    let mut model = read_model(&world.0.home.join("a.p3d"));
    model.lods[0].set_total_mass(3.0).expect("mass");
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);
    let (out, model) = world.edit(&["--mass", "25"]);
    assert_eq!(
        out,
        "mass: 25 kg on 4 points of LOD 2 (Geometry), removed from 1 other LOD\n"
    );
    assert_eq!(model.lods[0].total_mass().expect("mass"), None);
    assert_eq!(model.lods[2].total_mass().expect("mass"), Some(25.0));

    for bad in ["NaN", "inf", "1e39", "-1", "x"] {
        let err = world.fail(&["--mass", bad]);
        assert!(err.contains("mass"), "{bad}: {err}");
    }
    let mut model = read_model(&world.0.home.join("a.p3d"));
    model.lods.pop();
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);
    let err = world.fail(&["--mass", "1"]);
    assert!(err.contains("the model has no Geometry LOD"), "{err}");
}

#[test]
fn edit_puts_memory_points_in_a_new_memory_lod() {
    let world = Edit::new();
    let (out, model) = world.edit(&[
        "--memory-point",
        "axis=0,-1.5,0",
        "--memory-point=a=b=1,2,3",
    ]);
    assert_eq!(
        out,
        "memory point: \"axis\" is point 0 of LOD 3 (Memory) at (0, -1.5, 0)\n\
         memory point: \"a=b\" is point 1 of LOD 3 (Memory) at (1, 2, 3)\n"
    );
    let points = model.memory_points().expect("memory points");
    assert_eq!(points.len(), 2);

    for bad in [
        "axis",
        "axis=1,2",
        "axis=1,2,3,4",
        "axis=NaN,0,0",
        "axis=0,1e39,0",
    ] {
        let err = world.fail(&["--memory-point", bad]);
        assert!(err.contains("--memory-point"), "{bad}: {err}");
    }
    let err = world.fail(&["--add-proxy", "x=0,inf,0"]);
    assert!(err.contains("--add-proxy"), "{err}");
}

/// A property tag of a LOD, as `model check` reads it.
fn property_tag(lod: &mut LOD, name: &str, value: &str) {
    let mut data = name.as_bytes().to_vec();
    data.resize(64, 0);
    data.extend_from_slice(value.as_bytes());
    data.resize(128, 0);
    lod.taggs.push(Tagg::new(1, "#Property#", data));
}

#[test]
fn edit_sets_and_removes_properties() {
    let world = Edit::new();
    // without --property-lod the Geometry LOD
    let (out, model) = world.edit(&["--property", "autocenter=0", "--property", "note=a=b"]);
    assert_eq!(
        out,
        "property: \"autocenter\" = \"0\" in LOD 2 (Geometry)\n\
         property: \"note\" = \"a=b\" in LOD 2 (Geometry)\n"
    );
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        model.lods[2].properties(),
        [pair("autocenter", "0"), pair("note", "a=b")]
    );
    // with --property-lod, all LODs with that name or kind
    let (out, model) = world.edit(&["--property", "lodnoshadow=1", "--property-lod", "visual"]);
    assert_eq!(
        out,
        "property: \"lodnoshadow\" = \"1\" in LOD 0 (Resolution 1), LOD 1 (Resolution 2)\n"
    );
    assert!(
        model.lods[2].properties().is_empty(),
        "the visual LODs got it"
    );

    let long = format!("a={}", "x".repeat(63));
    for (args, wanted) in [
        (
            vec!["--property", "=0"],
            "--property must be a name, \"=\" and a value",
        ),
        (
            vec!["--property", "class"],
            "--property must be a name, \"=\" and a value",
        ),
        (
            vec!["--property", long.as_str()],
            "has 63 bytes; other tools cut a name or a value of more than 62",
        ),
        (
            vec!["--remove-property", "class"],
            "LOD 2 (Geometry) has no property \"class\"",
        ),
        (
            vec!["--property", "a=1", "--property-lod", "memory"],
            "--property-lod: the model has no LOD \"memory\"",
        ),
        (
            vec!["--mass", "1", "--property-lod", "0"],
            "--property-lod needs --property or --remove-property",
        ),
    ] {
        let err = world.fail(&args);
        assert!(err.contains(wanted), "{args:?}: {err}");
    }

    // an empty name is no property name
    assert!(
        world
            .fail(&["--remove-property", ""])
            .contains("--remove-property")
    );
}

#[test]
fn edit_sets_a_property_once_a_lod_has_it_twice() {
    let world = Edit::new();
    let mut model = read_model(&world.0.home.join("a.p3d"));
    property_tag(&mut model.lods[2], "Class", "house");
    property_tag(&mut model.lods[2], "class", "vehicle");
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);
    let (out, model) = world.edit(&["--property", "class=house"]);
    assert_eq!(out, "property: \"class\" = \"house\" in LOD 2 (Geometry)\n");
    assert_eq!(
        model.lods[2].properties(),
        [("class".to_string(), "house".to_string())]
    );
}

#[test]
fn edit_removes_a_property_before_it_sets_one() {
    let world = Edit::new();
    let (out, _) = world.edit(&["--property", "class=house"]);
    assert_eq!(out, "property: \"class\" = \"house\" in LOD 2 (Geometry)\n");
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");
    // the options are given in the reverse of the order in which they run
    let (out, model) = world.edit(&["--property", "class=vehicle", "--remove-property", "class"]);
    assert_eq!(
        out,
        "remove-property: \"class\" removed from LOD 2 (Geometry)\n\
         property: \"class\" = \"vehicle\" in LOD 2 (Geometry)\n"
    );
    assert_eq!(
        model.lods[2].properties(),
        [("class".to_string(), "vehicle".to_string())]
    );
}

#[test]
fn edit_removes_a_property_from_the_lods_that_have_it() {
    let world = Edit::new();
    let (out, _) = world.edit(&["--property", "lodnoshadow=1", "--property-lod", "visual"]);
    assert_eq!(
        out,
        "property: \"lodnoshadow\" = \"1\" in LOD 0 (Resolution 1), LOD 1 (Resolution 2)\n"
    );
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");
    // no --property-lod: the Geometry LOD, which has no property
    let err = world.fail(&["--remove-property", "lodnoshadow"]);
    assert!(
        err.contains("LOD 2 (Geometry) has no property \"lodnoshadow\""),
        "{err}"
    );
    let (out, model) = world.edit(&[
        "--remove-property",
        "lodnoshadow",
        "--property-lod",
        "visual",
    ]);
    assert_eq!(
        out,
        "remove-property: \"lodnoshadow\" removed from LOD 0 (Resolution 1), LOD 1 (Resolution 2)\n"
    );
    assert!(model.lods[0].properties().is_empty(), "{out}");
    assert!(model.lods[1].properties().is_empty(), "{out}");
    // several LODs, and none of them has the property
    let err = world.fail(&["--remove-property", "x", "--property-lod", "visual"]);
    assert!(
        err.contains("LOD 0 (Resolution 1), LOD 1 (Resolution 2) have no property \"x\""),
        "{err}"
    );
}

#[test]
fn edit_properties_need_a_geometry_lod() {
    let world = Edit::new();
    let mut model = read_model(&world.0.home.join("a.p3d"));
    model.lods.pop();
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("a.p3d"), &bytes);
    let err = world.fail(&["--property", "a=1"]);
    assert!(
        err.contains("--property: the model has no Geometry LOD"),
        "{err}"
    );
    let err = world.fail(&["--remove-property", "a"]);
    assert!(
        err.contains("--remove-property: the model has no Geometry LOD"),
        "{err}"
    );
    // --property-lod names the LOD, so a Geometry LOD is not necessary
    let (out, model) = world.edit(&["--property", "a=1", "--property-lod", "0"]);
    assert_eq!(out, "property: \"a\" = \"1\" in LOD 0 (Resolution 1)\n");
    assert_eq!(
        model.lods[0].properties(),
        [("a".to_string(), "1".to_string())]
    );
}

#[test]
fn edit_sets_the_points_of_an_axis() {
    let world = Edit::new();
    let (out, model) = world.edit(&["--memory-point", "door_axis=0,0,0;0,1,0"]);
    assert_eq!(
        out,
        "memory point: \"door_axis\" is points 0, 1 of LOD 3 (Memory) at (0, 0, 0), (0, 1, 0)\n"
    );
    let points = model.memory_points().expect("memory points");
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].1, [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);

    // the steps of #203: one position for an axis of two points
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");
    let err = world.fail(&["--memory-point", "door_axis=0,2,0"]);
    // the error names the selection and both numbers, and shows how to give both points, for the CLI and for
    // the MCP tool
    assert_eq!(
        err,
        "error: LOD Memory: memory point \"door_axis\": give 2 positions for the 2 points of the selection, \
         not 1; give one position for each point, as in --memory-point \"door_axis=x,y,z;x,y,z\" \
         (MCP tool model_edit: memory_points)\n"
    );
    // no other error gets that hint
    let err = world.fail(&["--memory-point", "#bad=0,0,0"]);
    assert!(err.contains("#bad"), "{err}");
    assert!(!err.contains("x,y,z;x,y,z"), "{err}");

    // both points take the new positions in their order
    let (out, model) = world.edit(&["--memory-point", "door_axis=0,2,0;0,3,0"]);
    assert_eq!(
        out,
        "memory point: \"door_axis\" is points 0, 1 of LOD 3 (Memory) at (0, 2, 0), (0, 3, 0)\n"
    );
    let points = model.memory_points().expect("memory points");
    assert_eq!(points[0].1, [[0.0, 2.0, 0.0], [0.0, 3.0, 0.0]]);
}

#[test]
fn edit_needs_a_position_for_each_point() {
    let world = Edit::new();
    for bad in [
        "axis=1,2,3;",
        "axis=;1,2,3",
        "axis=1,2,3;;4,5,6",
        "axis=1,2,3;4,5",
        "axis=1,2,3,4",
    ] {
        let err = world.fail(&["--memory-point", bad]);
        assert!(err.contains("--memory-point"), "{bad}: {err}");
    }
    // `--add-proxy` takes one position
    let err = world.fail(&["--add-proxy", "x=1,2,3;4,5,6"]);
    assert!(err.contains("--add-proxy"), "{err}");
}

#[test]
fn edits_run_in_the_documented_order() {
    let world = Edit::new();
    let (_, _) = world.edit(&[
        "--add-proxy",
        "x=9,9,9",
        "--add-proxy",
        "gone=9,9,9",
        "--property",
        "class=house",
    ]);
    fs::rename(world.0.home.join("b.p3d"), world.0.home.join("a.p3d")).expect("rename");
    // the options are given in the reverse of the order in which they run
    let (out, model) = world.edit(&[
        "--add-proxy",
        "y=1,2,3",
        "--memory-point",
        "m=1,2,3",
        "--mass",
        "8",
        "--material",
        "m.rvmat",
        "--copy-lod",
        "geometry=view-geometry",
        "--add-box",
        "geometry=0,0,0;1,1,1",
        "--property",
        "class=vehicle",
        "--remove-property",
        "class",
        "--triangulate",
        "--double-sided",
        "--move",
        "0,0,0",
        "--rotate",
        "y=90",
        "--scale",
        "2",
        "--remove-proxy",
        "proxy:gone.001",
        "--move-proxy",
        "proxy:x.001=4,5,6",
        "--turn-proxy",
        "proxy:x.001=0,0,1;0,1,0",
        "--from-blender",
    ]);
    let edits: Vec<&str> = out
        .lines()
        .map(|line| match line.split_once(':') {
            Some((name, _)) => name,
            None => line.split(' ').next().unwrap_or_default(),
        })
        .collect();
    assert_eq!(
        edits,
        [
            "from-blender",
            "remove-proxy",
            "scale",
            "rotate",
            "move",
            "moved",
            "double-sided",
            "triangulate",
            "remove-property",
            "property",
            "add-box",
            "copy-lod",
            "mass",
            "memory point",
            "move-proxy",
            "turn-proxy",
            "add-proxy"
        ]
    );
    assert_eq!(
        model.lods[2].properties(),
        [("class".to_string(), "vehicle".to_string())]
    );
    // the positions on the command line are not converted
    assert_eq!(
        model.lods[0].proxy("proxy:y.001").expect("proxy").position,
        [1.0, 2.0, 3.0]
    );
    // the move runs after the scale and the turn of the model, which move the proxy triangle too
    assert_eq!(
        model.lods[0].proxy("proxy:x.001").expect("proxy").position,
        [4.0, 5.0, 6.0]
    );
    let memory = model.memory_points().expect("memory points");
    assert_eq!(memory[0].1, [[1.0, 2.0, 3.0]]);
    // the quad and its twin are two triangles each, and the two proxies have one face each
    assert_eq!(model.lods[0].faces.len(), 6);
}

/// A LOD that is a closed box of 1 m from (0, 0, 0) to (1, 1, 1), with its faces and normals
/// pointing in. `model check` accepts it.
fn closed_box(resolution: f32) -> LOD {
    const QUADS: [([u32; 4], (f32, f32, f32)); 6] = [
        ([2, 3, 1, 0], (1.0, 0.0, 0.0)),
        ([5, 7, 6, 4], (-1.0, 0.0, 0.0)),
        ([1, 5, 4, 0], (0.0, 1.0, 0.0)),
        ([6, 7, 3, 2], (0.0, -1.0, 0.0)),
        ([4, 6, 2, 0], (0.0, 0.0, 1.0)),
        ([3, 7, 5, 1], (0.0, 0.0, -1.0)),
    ];
    let mut lod = LOD::new(resolution);
    for index in 0..8u32 {
        // the bit 2 of the index gives x, the bit 1 y and the bit 0 z
        let at = |bit: u32| if index >> bit & 1 == 0 { 0.0 } else { 1.0 };
        let mut point = Point::new();
        point.coords = (at(2), at(1), at(0));
        lod.points.push(point);
    }
    for (normal_index, (corners, normal)) in (0..).zip(QUADS) {
        lod.face_normals.push(normal);
        let mut face = Face::new();
        for point in corners {
            let mut vertex = Vertex::new();
            vertex.point_index = point;
            vertex.normal_index = normal_index;
            face.vertices.push(vertex);
        }
        face.material = "dz\\data\\data\\penetration\\wood.rvmat".to_string();
        lod.faces.push(face);
    }
    lod
}

/// A model for `--add-box`: a visual LOD that is a closed box of 1 m and an empty Geometry LOD.
fn collidable() -> Vec<u8> {
    let mut model = P3D::new(0x101);
    model.lods.push(closed_box(1.0));
    model.lods.push(LOD::new(1.0e13));
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

/// A world with the model `a.p3d` of [`collidable`].
fn collidable_world() -> World {
    let world = World::new();
    write(&world.home.join("a.p3d"), &collidable());
    world
}

/// A world with the bytes of this model in `a.p3d`.
fn world_of(model: &P3D) -> World {
    let world = World::new();
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.home.join("a.p3d"), &bytes);
    world
}

/// `model edit -f <args> a.p3d b.p3d` must succeed; its output and the new model.
fn edit_collidable(world: &World, args: &[&str]) -> (String, P3D) {
    let mut all = vec!["model", "edit", "-f"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["a.p3d", "b.p3d"]);
    let (code, out, err) = world.run(&all);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    (out, read_model(&world.home.join("b.p3d")))
}

/// `model edit <args> a.p3d b.p3d` must fail and write nothing; the error.
fn failed_edit(world: &World, args: &[&str]) -> String {
    let mut all = vec!["model", "edit"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["a.p3d", "b.p3d"]);
    let _ = fs::remove_file(world.home.join("b.p3d"));
    let (code, out, err) = world.run(&all);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(!world.home.join("b.p3d").exists(), "{err}");
    err
}

#[test]
fn edit_adds_boxes_as_components() {
    let world = collidable_world();
    let (out, model) = edit_collidable(
        &world,
        &[
            "--add-box",
            "geometry=visual",
            "--add-box",
            "fire-geometry=0,0,0;1,2,1",
            "--box-material",
            "dz\\data\\data\\penetration\\wood.rvmat",
            "--mass",
            "10",
        ],
    );
    assert_eq!(
        out,
        "add-box: \"Component01\" in LOD 1 (Geometry), from (0, 0, 0) to (1, 1, 1)\n\
         add-box: \"Component01\" in LOD 2 (Fire Geometry), from (0, 0, 0) to (1, 2, 1)\n\
         mass: 10 kg on 8 points of LOD 1 (Geometry)\n"
    );
    // the Fire Geometry LOD is new, and it is the last one
    assert_eq!(model.lods.len(), 3);
    assert_eq!(model.lods[2].resolution, 7.0e15);
    for index in [1, 2] {
        let lod = &model.lods[index];
        assert_eq!(lod.points.len(), 8, "LOD {index}");
        assert_eq!(lod.faces.len(), 6, "LOD {index}");
        assert!(
            lod.faces
                .iter()
                .all(|face| face.material == "dz\\data\\data\\penetration\\wood.rvmat"),
            "LOD {index}"
        );
        // the weight 1 for the points and the faces of the box
        assert_eq!(
            lod.selection("Component01")
                .expect("selection")
                .expect("selection"),
            dayzmake_core::p3d::Weights::new(vec![1; 8], vec![1; 6]),
            "LOD {index}"
        );
    }
    // the mass is on the Geometry LOD only
    assert_eq!(model.lods[1].total_mass().expect("mass"), Some(10.0));
    assert_eq!(model.lods[2].total_mass().expect("mass"), None);
    // the visual LOD does not change
    assert_eq!(model.lods[0].points.len(), 8);
    assert_eq!(model.lods[0].faces.len(), 6);

    // the check of the result has no error and no warning
    let (code, out, err) = world.run(&["model", "check", "b.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(
        out.contains("0 errors, 0 warnings"),
        "the result of the example: {out}"
    );
}

#[test]
fn edit_add_box_refuses() {
    let world = collidable_world();
    for (args, wanted) in [
        (
            vec!["--box-material", "a.rvmat"],
            "--box-material needs --add-box",
        ),
        (
            vec!["--add-box", "memory=0,0,0;1,1,1"],
            "--add-box: \"memory\" is not a collision LOD",
        ),
        (
            vec!["--add-box", "geometry=0,0,0;1,0.5"],
            "--add-box must be a LOD",
        ),
        (
            vec!["--add-box", "visual=0,0,0;1,1,1"],
            "--add-box: \"visual\" is not a collision LOD",
        ),
        (vec!["--add-box", "geometry=0,0,0;1,0,1"], "not above 1 mm"),
    ] {
        let err = failed_edit(&world, &args);
        assert!(err.contains(wanted), "{args:?}: {err}");
    }
    // a model without a visual LOD
    let mut model = read_model(&world.home.join("a.p3d"));
    model.lods.drain(..1);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.home.join("a.p3d"), &bytes);
    let err = failed_edit(&world, &["--add-box", "geometry=visual"]);
    assert!(
        err.contains("--add-box: the model has no visual LOD"),
        "{err}"
    );

    // a model whose visual LOD has no face
    let mut model = read_model(&world.home.join("a.p3d"));
    model.lods.insert(0, closed_box(1.0));
    model.lods[0].faces.clear();
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.home.join("a.p3d"), &bytes);
    let err = failed_edit(&world, &["--add-box", "geometry=visual"]);
    assert!(
        err.contains(
            "--add-box: LOD 0 (Resolution 1) has no face with a finite point, so it has no \
                      box"
        ),
        "{err}"
    );
}

#[test]
fn edit_copies_a_collision_lod() {
    let world = world_of(&collision_lods::house_model());
    let (out, model) = edit_collidable(
        &world,
        &[
            "--copy-lod",
            "geometry=view-geometry",
            "--copy-lod",
            "geometry=fire-geometry",
            "--material",
            collision_lods::COPY_MATERIAL,
        ],
    );
    assert_eq!(
        out,
        "copy-lod: LOD 1 (Geometry) to LOD 2 (View Geometry) (7 faces)\n\
         copy-lod: LOD 1 (Geometry) to LOD 3 (Fire Geometry) (7 faces)\n"
    );
    for index in [2, 3] {
        let lod = &model.lods[index];
        assert_eq!(lod.points.len(), collision_lods::POINTS, "LOD {index}");
        assert_eq!(lod.faces.len(), collision_lods::FACES, "LOD {index}");
        for selection in ["lid", "Component01", collision_lods::PROXY] {
            assert!(
                lod.selections().contains(&selection),
                "LOD {index}: {selection}"
            );
        }
        assert!(
            !lod.taggs.iter().any(|tagg| tagg.name == "#Mass#"),
            "LOD {index}"
        );
        assert_eq!(
            lod.properties(),
            [("autocenter".to_string(), "0".to_string())],
            "LOD {index}"
        );
        // the face 3 had no material, the proxy triangle has none
        assert_eq!(
            lod.faces[3].material,
            collision_lods::COPY_MATERIAL,
            "LOD {index}"
        );
        assert_eq!(
            lod.faces[0].material,
            collision_lods::MATERIAL,
            "LOD {index}"
        );
        assert_eq!(lod.faces[6].material, "", "LOD {index}");
    }
    // the check of the result has no error and no warning
    let (code, out, err) = world.run(&["model", "check", "b.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("0 errors, 0 warnings"), "{out}");
}

#[test]
fn edit_copies_a_box_of_the_same_call() {
    let world = world_of(&collision_lods::house_model());
    let (out, model) = edit_collidable(
        &world,
        &[
            "--add-box",
            "geometry=visual",
            "--copy-lod",
            "geometry=fire-geometry",
            "--material",
            collision_lods::COPY_MATERIAL,
            "--mass",
            "10",
        ],
    );
    assert_eq!(
        out,
        "add-box: \"Component02\" in LOD 1 (Geometry), from (0, 0, 0) to (2, 2, 2)\n\
         copy-lod: LOD 1 (Geometry) to LOD 2 (Fire Geometry) (13 faces)\n\
         mass: 10 kg on 19 points of LOD 1 (Geometry)\n"
    );
    // the copy has the box of this call, and the mass of the call does not go to it
    let fire = &model.lods[2];
    assert_eq!(fire.points.len(), 19);
    assert_eq!(fire.faces.len(), 13);
    assert!(fire.selections().contains(&"Component02"));
    // 10 kg over 19 points, as exact as f32 can be
    let mass = model.lods[1]
        .total_mass()
        .expect("mass")
        .unwrap_or_default();
    assert!((mass - 10.0).abs() < 1.0e-5, "{mass}");
    assert_eq!(fire.total_mass().expect("mass"), None);
    let (code, out, err) = world.run(&["model", "check", "b.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("0 errors, 0 warnings"), "{out}");
}

#[test]
fn edit_copies_the_geometry_lod_without_a_material() {
    let world = world_of(&collision_lods::house_model());
    let (out, model) = edit_collidable(&world, &["--copy-lod", "geometry=fire-geometry"]);
    assert_eq!(
        out,
        "copy-lod: LOD 1 (Geometry) to LOD 2 (Fire Geometry) (7 faces)\n"
    );
    // the face without a material stays without one, and the other faces keep theirs
    let fire = &model.lods[2];
    assert_eq!(fire.faces.len(), collision_lods::FACES);
    assert_eq!(fire.faces[3].material, "");
    assert_eq!(fire.faces[0].material, collision_lods::MATERIAL);
    // `model check` reports the face, and the edit is no error
    let (code, out, err) = world.run(&["model", "check", "b.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("model-no-surface-material"), "{out}");
}

#[test]
fn edit_copy_lod_refuses() {
    let world = world_of(&collision_lods::house_model());
    for (args, wanted) in [
        (vec!["--material", "x.rvmat"], "--material needs --copy-lod"),
        (vec!["--copy-lod", "geometry=geometry"], "they must differ"),
        (
            vec!["--copy-lod", "memory=view-geometry"],
            "is not a collision LOD",
        ),
        (vec!["--copy-lod", "geometry"], "must be a source LOD"),
        (
            vec!["--copy-lod", "fire-geometry=view-geometry"],
            "the model has no Fire Geometry LOD",
        ),
    ] {
        let err = failed_edit(&world, &args);
        assert!(err.contains(wanted), "{args:?}: {err}");
    }
}

#[test]
fn edit_in_place_needs_force() {
    let world = Edit::new();
    let before = fs::read(world.0.home.join("a.p3d")).expect("read");
    let (code, out, err) = world
        .0
        .run(&["model", "edit", "--triangulate", "a.p3d", "a.p3d"]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert_eq!(fs::read(world.0.home.join("a.p3d")).expect("read"), before);
    let (code, out, err) = world
        .0
        .run(&["model", "edit", "-f", "--triangulate", "a.p3d", "a.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(
        read_model(&world.0.home.join("a.p3d")).lods[0].faces.len(),
        2
    );
}

/// The names of the files in the home folder, sorted.
fn files(world: &World) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(&world.home)
        .expect("home")
        .map(|entry| entry.expect("entry").file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_failed_edit_leaves_the_target() {
    let world = Edit::new();
    write(&world.0.home.join("b.p3d"), b"old");
    let before = fs::read(world.0.home.join("a.p3d")).expect("read");
    // the first edit changes the model, the second one fails
    let edits: [&[&str]; 3] = [
        &["--from-blender", "--remove-proxy", "proxy:none.001"],
        &["--triangulate", "--add-proxy", "x.p3d=0,0,0"],
        &[
            "--memory-point",
            "m=0,0,0",
            "--move-proxy",
            "proxy:none.001=1,2,3",
        ],
    ];
    for target in ["a.p3d", "b.p3d"] {
        for edit in edits {
            let mut args = vec!["model", "edit", "-f"];
            args.extend_from_slice(edit);
            args.extend_from_slice(&["a.p3d", target]);
            let (code, out, err) = world.0.run(&args);
            assert_eq!((code, out.as_str()), (1, ""), "{err}");
        }
    }
    assert_eq!(fs::read(world.0.home.join("a.p3d")).expect("read"), before);
    assert_eq!(fs::read(world.0.home.join("b.p3d")).expect("read"), b"old");
    assert_eq!(files(&world.0), ["a.p3d", "b.p3d"]);
}

#[test]
fn an_edit_in_place_through_a_link_keeps_the_link() {
    let world = Edit::new();
    let file = world.0.home.join("a.p3d");
    let link = world.0.home.join("link.p3d");
    symlink("a.p3d", &link).expect("symlink");
    let before = fs::read(&file).expect("read");
    let is_link = || {
        fs::symlink_metadata(&link)
            .expect("metadata")
            .file_type()
            .is_symlink()
    };
    let edit = |more: &[&str]| {
        let mut args = vec!["model", "edit", "-f", "--triangulate"];
        args.extend_from_slice(more);
        args.extend_from_slice(&["link.p3d", "link.p3d"]);
        world.0.run(&args)
    };

    let (code, _, err) = edit(&["--remove-proxy", "proxy:none.001"]);
    assert_eq!(code, 1, "{err}");
    assert!(is_link());
    assert_eq!(fs::read(&file).expect("read"), before);
    assert_eq!(files(&world.0), ["a.p3d", "link.p3d"]);

    let (code, out, err) = edit(&[]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(is_link());
    assert_eq!(read_model(&file).lods[0].faces.len(), 2);
    assert_eq!(files(&world.0), ["a.p3d", "link.p3d"]);
}

/// The model of [`editable`] with a proxy `x.001` in the first LOD and `count` more tags in
/// it: copies of that selection, each with the name `name(index)`.
fn many_selections(world: &Edit, count: u32, name: impl Fn(u32) -> String) {
    let path = world.0.home.join("a.p3d");
    let mut model = read_model(&path);
    model.lods[0]
        .add_proxy("x", 1, &ProxyPlacement::at([0.0; 3]))
        .expect("add");
    let proxy = model.lods[0]
        .taggs
        .iter()
        .find(|tagg| tagg.name == "proxy:x.001")
        .expect("proxy")
        .clone();
    for index in 0..count {
        let mut tagg = proxy.clone();
        tagg.name = name(index);
        model.lods[0].taggs.push(tagg);
    }
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&path, &bytes);
}

#[test]
fn edit_finds_a_free_proxy_number_among_many() {
    let world = Edit::new();
    many_selections(&world, 60_000, |i| format!("PROXY:X.{:03}", i + 2));
    let (out, _) = world.edit(&["--add-proxy", "x=0,0,0"]);
    assert_eq!(
        out,
        "add-proxy: \"proxy:x.60002\" at (0, 0, 0) in 2 visual LODs\n"
    );
}

#[test]
fn edit_refuses_a_proxy_selection_that_a_lod_has_more_than_once() {
    let world = Edit::new();
    many_selections(&world, 20_000, |_| "proxy:x.001".to_string());
    let err = world.fail(&["--remove-proxy", "proxy:x.001"]);
    assert!(
        err.contains("LOD 0 (Resolution 1) has 20001 selections with the name \"proxy:x.001\""),
        "{err}"
    );
    assert!(
        err.contains("--remove-proxy needs a name that one selection has"),
        "{err}"
    );
    // the other proxy edits name their option in front
    for (option, value) in [
        ("--move-proxy", "proxy:x.001=1,2,3"),
        ("--turn-proxy", "proxy:x.001=0,0,1;0,1,0"),
    ] {
        let err = world.fail(&[option, value]);
        assert!(
            err.contains(&format!(
                "{option}: LOD 0 (Resolution 1) has 20001 selections with the name \
                     \"proxy:x.001\""
            )),
            "{err}"
        );
    }
}

#[test]
fn edit_without_an_edit_fails() {
    let world = Edit::new();
    let err = world.fail(&[]);
    assert!(err.contains("no edit is given"), "{err}");
}

#[test]
fn edit_rejects_a_binarized_model() {
    let world = Edit::new();
    write(&world.0.home.join("a.p3d"), &cube(1.0));
    let err = world.fail(&["--triangulate"]);
    assert!(
        err.contains("a.p3d: this is a binarized ODOL model"),
        "{err}"
    );
}

#[test]
fn export_then_import_gives_the_same_file() {
    let world = Edit::new();
    let home = &world.0.home;
    let ran = world.0.run(&["model", "export", "a.p3d", "a.json"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    let ran = world.0.run(&["model", "import", "a.json", "b.p3d"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    let source = fs::read(home.join("a.p3d")).expect("read");
    assert_eq!(fs::read(home.join("b.p3d")).expect("read"), source);
    assert!(!world.0.cache.exists(), "no index is built");

    // an existing target stays without -f
    for args in [["export", "a.p3d", "a.json"], ["import", "a.json", "b.p3d"]] {
        let (code, out, err) = world.0.run(&["model", args[0], args[1], args[2]]);
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        assert!(err.contains("already exists. Use --force"), "{err}");
        let ran = world.0.run(&["model", args[0], "-f", args[1], args[2]]);
        assert_eq!(ran, (0, String::new(), String::new()));
    }
}

#[test]
fn import_reads_a_file_with_a_byte_order_mark() {
    let world = Edit::new();
    let home = &world.0.home;
    let ran = world.0.run(&["model", "export", "a.p3d", "a.json"]);
    assert_eq!(ran.0, 0, "{ran:?}");
    let text = fs::read_to_string(home.join("a.json")).expect("read");
    write(&home.join("bom.json"), format!("\u{feff}{text}").as_bytes());
    let ran = world.0.run(&["model", "import", "bom.json", "b.p3d"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    let source = fs::read(home.join("a.p3d")).expect("read");
    assert_eq!(fs::read(home.join("b.p3d")).expect("read"), source);
}

#[test]
fn export_to_stdout() {
    let world = Edit::new();
    let (code, out, err) = world.0.run(&["model", "export", "a.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(
        out.starts_with("{\"format\":\"dayzmake-mlod\",\"format_version\":1,"),
        "{out}"
    );
    assert!(out.ends_with("]}\n"), "{out}");
    let ran = world.0.run(&["model", "export", "a.p3d", "a.json"]);
    assert_eq!(ran.0, 0, "{ran:?}");
    assert_eq!(
        fs::read_to_string(world.0.home.join("a.json")).expect("read"),
        out
    );
}

#[test]
fn import_of_bad_json_names_the_place_and_writes_nothing() {
    let world = Edit::new();
    let home = &world.0.home;
    let fail = |text: &str| {
        write(&home.join("bad.json"), text.as_bytes());
        let (code, out, err) = world.0.run(&["model", "import", "bad.json", "b.p3d"]);
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        assert!(!home.join("b.p3d").exists(), "{err}");
        assert!(
            err.starts_with("error: bad.json: invalid model JSON: "),
            "{err}"
        );
        err
    };
    let head = "{\"format\":\"dayzmake-mlod\",\"format_version\":1,\"version\":257,\"lods\":[";
    let err = fail(&format!("{head}\n{{\"resolution\":true}}]}}"));
    assert!(err.contains("at line 2 column 19"), "{err}");
    let err = fail("{\"format\":\"dayzmake-mlod\",\"format_version\":9}");
    assert!(err.contains('9'), "{err}");

    // a target of an earlier import stays with -f
    write(&home.join("b.p3d"), b"old");
    let (code, _, err) = world.0.run(&["model", "import", "-f", "bad.json", "b.p3d"]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(fs::read(home.join("b.p3d")).expect("read"), b"old");
}

#[test]
fn import_refuses_a_text_that_is_too_large_or_not_a_file() {
    let world = Edit::new();
    let home = &world.0.home;
    // a sparse file: only its length counts, it is not read
    let length = u64::try_from(dayzmake_core::p3d::json::MAX_JSON_BYTES).expect("u64") + 1;
    fs::File::create(home.join("big.json"))
        .and_then(|file| file.set_len(length))
        .expect("sparse file");
    for (source, why) in [
        ("big.json", "more than 536870912 bytes"),
        ("/dev/zero", "not a regular file"),
    ] {
        let (code, out, err) = world.0.run(&["model", "import", source, "b.p3d"]);
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        assert!(err.contains(why), "{err}");
        assert!(!home.join("b.p3d").exists(), "{err}");
    }
    let (code, _, err) = world.0.run(&["model", "export", "/dev/zero", "a.json"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("not a regular file"), "{err}");
    assert!(!home.join("a.json").exists(), "{err}");
}

#[test]
fn export_of_a_binarized_model_fails() {
    let world = Edit::new();
    write(&world.0.home.join("gate.p3d"), &gate());
    for target in [&["a.json"][..], &[][..]] {
        let mut args = vec!["model", "export", "gate.p3d"];
        args.extend_from_slice(target);
        let (code, out, err) = world.0.run(&args);
        assert_eq!((code, out.as_str()), (1, ""), "{err}");
        assert!(
            err.contains("gate.p3d: this is a binarized ODOL model"),
            "{err}"
        );
    }
    assert!(!world.0.home.join("a.json").exists());
}

/// A model with `count` LODs, each of them a triangle with the name `Resolution <resolution>`.
fn many_lods(count: usize) -> Vec<u8> {
    let mut model = P3D::new(0x101);
    for index in 0..count {
        let resolution = f32::from(u16::try_from(index).expect("a small count"));
        let mut lod = LOD::new(1.0 + resolution);
        lod.points = vec![Point::new(); 3];
        lod.points[1].coords = (1.0, 0.0, 0.0);
        lod.points[2].coords = (0.0, 1.0, 0.0);
        lod.face_normals.push((0.0, 0.0, -1.0));
        let mut face = Face::new();
        face.vertices = (0..3)
            .map(|point| {
                let mut vertex = Vertex::new();
                vertex.point_index = point;
                vertex
            })
            .collect();
        lod.faces.push(face);
        model.lods.push(lod);
    }
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

/// A model with two visual LODs of the resolution 1, a Memory LOD, and a Resolution 2 LOD with a
/// proxy.
fn two_visuals() -> Vec<u8> {
    let mut model = P3D::read(&mut std::io::Cursor::new(many_lods(4))).expect("read MLOD");
    model.lods[1].resolution = 1.0;
    model.lods[2].resolution = 1.0e15;
    model.lods[3]
        .add_proxy("dz\\x", 1, &ProxyPlacement::at([0.0; 3]))
        .expect("add the proxy");
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    bytes
}

/// The indexes of the LODs of an export that is partial.
fn partial_indexes(text: &str) -> Vec<Value> {
    let value: Value = serde_json::from_str(text).expect("the JSON");
    assert_eq!(value["partial"], serde_json::json!(true), "{text}");
    value["lods"]
        .as_array()
        .expect("LODs")
        .iter()
        .map(|lod| lod["index"].clone())
        .collect()
}

#[test]
fn export_writes_the_lods_that_lod_names() {
    let world = World::new();
    write(&world.home.join("v.p3d"), &two_visuals());

    // A kind and an index, in the order of the file.
    let (code, out, err) =
        world.run(&["model", "export", "--lod", "memory", "--lod", "0", "v.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}{err}");
    assert_eq!(
        partial_indexes(&out),
        [serde_json::json!(0), serde_json::json!(2)]
    );
    // A name that two LODs have gives both.
    let (code, out, err) = world.run(&["model", "export", "--lod", "Resolution 1", "v.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}{err}");
    assert_eq!(
        partial_indexes(&out),
        [serde_json::json!(0), serde_json::json!(1)]
    );
    // An index gives one LOD.
    let (code, out, err) = world.run(&["model", "export", "--lod", "1", "v.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}{err}");
    assert_eq!(partial_indexes(&out), [serde_json::json!(1)]);
    // An index that is named twice counts one time.
    let (code, out, err) = world.run(&["model", "export", "--lod", "1", "--lod", "1", "v.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}{err}");
    assert_eq!(partial_indexes(&out), [serde_json::json!(1)]);

    // Without --lod the text has all LODs and no mark of a partial export.
    let (code, out, err) = world.run(&["model", "export", "v.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{err}");
    assert!(!out.contains("\"partial\""), "{out}");
    assert!(!out.contains("\"index\""), "{out}");
    assert!(out.contains("proxy:dz"), "{out}");

    // --no-proxies leaves the proxy out, also when it gives all LODs.
    let (code, out, err) = world.run(&["model", "export", "--no-proxies", "v.p3d"]);
    assert_eq!((code, err.as_str()), (0, ""), "{err}");
    assert!(!out.contains("proxy:"), "{out}");
    assert_eq!(
        partial_indexes(&out),
        [0, 1, 2, 3].map(|index| serde_json::json!(index))
    );
}

#[test]
fn export_refuses_a_lod_value_that_finds_no_lod() {
    let world = Edit::new();
    let (code, out, err) = world
        .0
        .run(&["model", "export", "--lod", "9", "a.p3d", "a.json"]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert_eq!(
        err,
        "error: a.p3d: the model has no LOD \"9\"; it has 0 (Resolution 1), 1 (Resolution 2), \
         2 (Geometry)\n"
    );
    assert!(!world.0.home.join("a.json").exists());

    // Also when another value finds a LOD.
    let (code, _, err) = world
        .0
        .run(&["model", "export", "--lod", "0", "--lod", "9", "a.p3d"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("the model has no LOD \"9\""), "{err}");

    // The list ends after 20 LODs.
    write(&world.0.home.join("b.p3d"), &many_lods(21));
    let (code, _, err) = world.0.run(&["model", "export", "--lod", "x", "b.p3d"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("19 (Resolution 20), and 1 more"), "{err}");
    assert!(!err.contains("20 (Resolution 21)"), "{err}");

    // A model without LODs.
    let model = P3D::new(0x101);
    let mut bytes = Vec::new();
    model.write(&mut bytes).expect("write MLOD");
    write(&world.0.home.join("c.p3d"), &bytes);
    let (code, _, err) = world.0.run(&["model", "export", "--lod", "0", "c.p3d"]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("the model has no LOD \"0\"; it has no LODs"),
        "{err}"
    );
}

#[test]
fn import_refuses_a_partial_export() {
    let world = Edit::new();
    let (code, _, err) = world
        .0
        .run(&["model", "export", "--lod", "0", "a.p3d", "a.json"]);
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = world.0.run(&["model", "import", "a.json", "b.p3d"]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(
        err.contains(
            "a.json: invalid model JSON: this is a partial export; import needs an export with \
             all LODs and proxies"
        ),
        "{err}"
    );
    assert!(!world.0.home.join("b.p3d").exists(), "{err}");
}

#[test]
fn export_writes_a_glb_file() {
    let world = Edit::new();
    let home = &world.0.home;
    let ran = world.0.run(&["model", "export", "a.p3d", "a.GLB"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    let bytes = fs::read(home.join("a.GLB")).expect("read");
    assert!(
        bytes.starts_with(b"glTF"),
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    // No path of this computer is in the file.
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("a.p3d"), "{text}");
    assert!(!text.contains(&home.display().to_string()), "{text}");
    // The ending selects the format in any case of its letters.
    let ran = world.0.run(&["model", "export", "a.p3d", "b.glb"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    assert!(
        fs::read(home.join("b.glb"))
            .expect("read")
            .starts_with(b"glTF")
    );
    // An existing target needs -f.
    let (code, _, err) = world.0.run(&["model", "export", "a.p3d", "a.GLB"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("already exists. Use --force"), "{err}");
    let ran = world.0.run(&["model", "export", "-f", "a.p3d", "a.GLB"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    // Every other target stays JSON.
    let ran = world.0.run(&["model", "export", "a.p3d", "a.txt"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    let text = fs::read_to_string(home.join("a.txt")).expect("read");
    assert!(text.starts_with("{\"format\":\"dayzmake-mlod\""), "{text}");
}

#[test]
fn export_of_a_glb_file_takes_one_lod() {
    let world = Edit::new();
    let home = &world.0.home;
    // The index and the proxies of a model with one visual LOD.
    let ran = world.0.run(&[
        "model",
        "export",
        "--lod",
        "1",
        "--no-proxies",
        "a.p3d",
        "b.glb",
    ]);
    assert_eq!(ran, (0, String::new(), String::new()));
    let text = String::from_utf8_lossy(&fs::read(home.join("b.glb")).expect("read")).into_owned();
    assert!(text.contains("Resolution 2"), "{text}");
    // Without --lod the export takes the first visual LOD.
    let ran = world.0.run(&["model", "export", "a.p3d", "c.glb"]);
    assert_eq!(ran, (0, String::new(), String::new()));
    let text = String::from_utf8_lossy(&fs::read(home.join("c.glb")).expect("read")).into_owned();
    assert!(text.contains("Resolution 1"), "{text}");

    // Two LODs are one too many, and the command writes nothing.
    let (code, out, err) = world
        .0
        .run(&["model", "export", "--lod", "visual", "a.p3d", "d.glb"]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert_eq!(err, "error: a GLB file has one LOD; --lod selects 2\n");
    assert!(!home.join("d.glb").exists(), "{err}");

    // A value that names no LOD gives the error of the JSON export.
    let (code, _, err) = world
        .0
        .run(&["model", "export", "--lod", "9", "a.p3d", "e.glb"]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("a.p3d: the model has no LOD \"9\"; it has"),
        "{err}"
    );
    assert!(!home.join("e.glb").exists(), "{err}");

    // A LOD without faces.
    let (code, _, err) = world
        .0
        .run(&["model", "export", "--lod", "2", "a.p3d", "f.glb"]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(err, "error: a.p3d: the LOD has no faces\n");
    assert!(!home.join("f.glb").exists(), "{err}");

    // A binarized model has no GLB file.
    write(&home.join("gate.p3d"), &gate());
    let (code, _, err) = world.0.run(&["model", "export", "gate.p3d", "gate.glb"]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("gate.p3d: this is a binarized ODOL model"),
        "{err}"
    );
    assert!(!home.join("gate.glb").exists(), "{err}");
}

/// #192: the cache does not keep the warnings of the folder walk. Its key has only the PBOs, so such a warning
/// would stay after the folder can be read again.
#[test]
fn a_folder_warning_is_given_once_and_not_after_the_folder_can_be_read() {
    let world = World::new();
    let locked = world.game.join("locked");
    fs::create_dir_all(&locked).expect("mkdir");
    let set = |mode| {
        fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).expect("mode");
    };
    set(0o000);
    if fs::read_dir(&locked).is_ok() {
        set(0o755);
        return; // root reads it all the same
    }
    let game = world.game.to_str().expect("utf-8").to_string();
    let args = ["model", "find", "--dayz", &game, "chair"];
    let first = world.run(&args);
    let second = world.run(&args);
    set(0o755);
    let third = world.run(&args);

    for (code, out, err) in [&first, &second] {
        assert_eq!(*code, 0, "{out}{err}");
        assert_eq!(err.matches("some files are missing").count(), 1, "{err}");
        assert!(!err.contains("some models are missing"), "{err}");
    }
    assert_eq!(third.0, 0, "{}", third.2);
    assert!(!third.2.contains("are missing"), "{}", third.2);
}

/// The PBOs and folders that cannot be read are named one time each. With `-v` all of them are named, also more
/// than the quota of one sink, on the run that builds the cache and on the run that uses it.
#[test]
fn many_unreadable_pbos_and_folders_are_each_named_once() {
    let world = World::new();
    for at in 0..12 {
        write(
            &world.game.join(format!("Addons/bad{at:02}.pbo")),
            b"nonsense",
        );
    }
    let locked: Vec<PathBuf> = (0..12)
        .map(|at| world.game.join(format!("locked{at:02}")))
        .collect();
    let set = |mode| {
        for folder in &locked {
            fs::create_dir_all(folder).expect("mkdir");
            fs::set_permissions(folder, fs::Permissions::from_mode(mode)).expect("mode");
        }
    };
    set(0o000);
    let readable = fs::read_dir(&locked[0]).is_ok(); // root reads it all the same
    let game = world.game.to_str().expect("utf-8").to_string();
    let args = ["model", "find", "-v", "--dayz", &game, "chair"];
    let runs = [world.run(&args), world.run(&args)];
    set(0o755);
    for (code, out, err) in &runs {
        assert_eq!(*code, 0, "{out}{err}");
        assert_eq!(err.matches("[api-bad-pbo]").count(), 12, "{err}");
        if !readable {
            assert_eq!(err.matches("some files are missing").count(), 12, "{err}");
            assert!(!err.contains("some models are missing"), "{err}");
        }
    }
}

/// The synthetic house of the tests of core, as an MLOD file.
fn house_file() -> Vec<u8> {
    house_mlod::mlod(&house::house())
}

/// The house of the tests, lifted by `by` metres: its lowest floor is at 0.1 m + `by`.
fn raised_house(by: f32) -> Vec<u8> {
    let mut meshes = house::house();
    for mesh in [Some(&mut meshes.collision), meshes.roadway.as_mut()] {
        let Some(mesh) = mesh else { continue };
        for point in &mut mesh.positions {
            point[1] += by;
        }
    }
    house_mlod::mlod(&meshes)
}

const HOUSES: &str = r#"
class CfgVehicles {
    class Land_House { scope = 2; model = "\dz\h\house.p3d"; };
    class Land_House_Turned: Land_House { reversed = 1; };
};
class CfgWeapons { class Twin { scope = 2; model = "\dz\h\house.p3d"; }; };
class CfgMagazines { class Twin { scope = 2; model = "\dz\x\gate.p3d"; }; };
"#;

impl World {
    fn houses() -> World {
        let world = World::new();
        write(
            &world.game.join("Addons/houses.pbo"),
            &support::raw_pbo(
                &[
                    ("config.cpp", HOUSES.as_bytes()),
                    ("house.p3d", &house_file()),
                ],
                &[("prefix", "dz\\h")],
            ),
        );
        world
    }

    /// `model plan` of `name` into a new `file`; the call must succeed. Returns the bytes of the target and the
    /// output.
    fn plan(&self, name: &str, file: &str, args: &[&str]) -> (Vec<u8>, String) {
        let target = self.home.join(file);
        let mut all = vec!["-f"];
        all.extend_from_slice(args);
        all.push(name);
        all.push(target.to_str().expect("utf-8"));
        let out = self.model("plan", &all);
        (fs::read(target).expect("a plan"), out)
    }

    /// `model plan` that fails. Returns the message.
    fn plan_error(&self, args: &[&str]) -> String {
        let game = self.game.to_str().expect("utf-8");
        let mut all = vec!["model", "plan", "--dayz", game];
        all.extend_from_slice(args);
        let (code, out, err) = self.run(&all);
        assert_ne!(code, 0, "{out}{err}");
        err
    }
}

const NO_BUILDING: &str = "No doors:   no building, so doors are not searched. A building has a body of at least 9 m2 \
     between 0.3 and 2.5 m over the zero, reaches 1.8 m over the zero and is at most 300 m long, wide and high.\n";

const NO_COMPONENTS: &str = "No doors:   the Geometry LOD has no selections Component01, Component02, ... with faces, so \
     doors are not searched.\n";

#[test]
fn plan_of_a_low_model_says_what_a_building_is() {
    let world = World::new();
    let low = house::model(
        &[house::Block([-5.0, 0.0, -3.0], [5.0, 1.0, 3.0])],
        &[],
        &[],
    );
    write(&world.home.join("low.p3d"), &house_mlod::mlod(&low));
    let (code, out, err) = world.run(&["model", "plan", "low.p3d", "low.svg"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, NO_BUILDING);
}

#[test]
fn plan_of_a_model_without_components_says_what_is_missing() {
    let world = World::new();
    let mut meshes = house::house();
    let selections = &mut meshes.collision.selections;
    selections.retain(|selection| !selection.name.starts_with("Component"));
    write(&world.home.join("raw.p3d"), &house_mlod::mlod(&meshes));
    let (code, out, err) = world.run(&["model", "plan", "raw.p3d", "raw.svg"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, format!("{NO_COMPONENTS}{HOUSE_STOREYS}"));
}

fn svg(bytes: Vec<u8>) -> String {
    let text = String::from_utf8(bytes).expect("UTF-8");
    assert!(text.starts_with("<svg "), "{text}");
    text
}

fn side_and_corner(png: &[u8]) -> ((u32, u32), [u8; 4]) {
    let picture = image::load_from_memory(png).expect("PNG").to_rgba8();
    (picture.dimensions(), picture.get_pixel(0, 0).0)
}

/// The line about the storeys of the house of the tests: floors at 0.1 m and 2.5 m.
const HOUSE_STOREYS: &str = "Storeys:    2, the walls cut at 1.30 m and 3.70 m\n";

#[test]
fn plan_writes_svg_and_png_by_extension() {
    let world = World::houses();
    let (plan, out) = world.plan("Land_House", "house.svg", &[]);
    assert_eq!(out, HOUSE_STOREYS);
    let plan = svg(plan);
    for class in ["walls", "rect", "floor l0", "door", "opening"] {
        assert!(plan.contains(&format!("class=\"{class}\"")), "{class}");
    }
    // the inner door is at the cut of 1.2 m, and not at a cut over its leaf
    assert!(plan.contains("class=\"inner\""));
    let high = svg(world.plan("Land_House", "high.SVG", &["--cut", "2.5"]).0);
    assert!(!high.contains("class=\"inner\""));
    let low = world.plan("Land_House", "low.svg", &["--cut", "-0.5"]).0;
    assert_ne!(svg(low), plan);

    let png = world.plan("Land_House", "house.png", &[]).0;
    assert_eq!(
        side_and_corner(&png),
        ((1024, 1024), [0xfb, 0xfd, 0xfd, 255])
    );
    let small = world
        .plan(
            "Land_House",
            "small.PNG",
            &["--size", "200", "--background", "dark"],
        )
        .0;
    assert_eq!(
        side_and_corner(&small),
        ((200, 200), [0x26, 0x32, 0x37, 255])
    );
}

#[test]
fn plan_of_a_class_a_path_and_a_loose_file() {
    let world = World::houses();
    let class = world.plan("Land_House", "class.svg", &[]).0;
    let path = world.plan("dz/h/house.p3d", "path.svg", &[]).0;
    write(&world.home.join("loose.p3d"), &house_file());
    let loose = world.plan("loose.p3d", "loose.svg", &[]).0;
    assert_eq!(class, path);
    assert_eq!(class, loose);
}

/// The house of the tests at the path of a game model that has a shipped correction of its category and style.
#[test]
fn the_plan_of_a_catalogue_model_names_its_shipped_correction() {
    let world = World::new();
    write(
        &world.game.join("Addons/hotel.pbo"),
        &support::raw_pbo(
            &[("hotel.p3d", &house_file())],
            &[("prefix", "dz\\structures\\specific\\hotel")],
        ),
    );
    let (_, out) = world.plan("dz/structures/specific/hotel/hotel.p3d", "hotel.svg", &[]);
    assert_eq!(
        out,
        format!(
            "Corrected:  category, style. The shipped correction is for another version of the model: its \
             entrances and storeys do not count.\n{HOUSE_STOREYS}"
        )
    );
    // a loose file has no correction
    write(&world.home.join("hotel.p3d"), &house_file());
    assert_eq!(world.plan("hotel.p3d", "loose.svg", &[]).1, HOUSE_STOREYS);
}

#[test]
fn an_mlod_file_has_a_plan() {
    let world = World::new();
    write(&world.home.join("sub/house.p3d"), &house_file());
    // no --dayz, and no Steam install
    let (code, out, err) = world.run(&["model", "plan", "sub/house.p3d", "house.svg"]);
    assert_eq!(code, 0, "{out}{err}");
    let plan = svg(fs::read(world.home.join("house.svg")).expect("the plan"));
    assert!(plan.contains("class=\"door\""));
    assert!(!world.cache.exists(), "a loose file builds no index");
}

#[test]
fn a_model_that_is_no_building_has_a_plan_without_rectangle() {
    let world = World::new();
    let (plan, out) = world.plan("Land_Gate", "gate.svg", &[]);
    assert_eq!(out, NO_COMPONENTS);
    let plan = svg(plan);
    assert!(plan.contains("class=\"zero\""));
    for class in ["rect", "door", "opening"] {
        assert!(!plan.contains(&format!("class=\"{class}\"")), "{class}");
    }
}

#[test]
fn the_plan_of_a_turned_class_has_the_axes_of_the_file() {
    let world = World::houses();
    let (turned, out) = world.plan("Land_House_Turned", "turned.svg", &[]);
    assert_eq!(turned, world.plan("Land_House", "house.svg", &[]).0);
    assert_eq!(
        out,
        format!(
            "Turned:     placed by class name, the game turns it by 180 degrees (reversed = 1).\n            \
             The plan has the axes of the model file, not those of the game.\n{HOUSE_STOREYS}"
        )
    );
}

#[test]
fn without_a_cut_the_plan_is_over_the_lowest_floor() {
    let world = World::houses();
    // the lowest floor of the house is at 0.1 m
    assert_eq!(
        world.plan("Land_House", "default.svg", &[]).0,
        world.plan("Land_House", "at.svg", &["--cut", "1.3"]).0
    );
    // a house on a base of 1.4 m: its walls are cut at 2.7 m, not at 1.2 m
    write(&world.home.join("raised.p3d"), &raised_house(1.4));
    let target = world.home.join("raised.svg");
    let out = world.model(
        "plan",
        &["-f", "raised.p3d", target.to_str().expect("utf-8")],
    );
    assert_eq!(out, "Storeys:    2, the walls cut at 2.70 m and 5.10 m\n");
    let plan = svg(fs::read(&target).expect("the plan"));
    let at = world.plan("raised.p3d", "at.svg", &["--cut", "2.7"]).0;
    assert_eq!(plan.as_bytes(), at.as_slice());
}

#[test]
fn cut_all_writes_one_plan_for_each_storey() {
    let world = World::houses();
    let target = world.home.join("house.svg");
    let out = world.model(
        "plan",
        &[
            "-f",
            "--cut",
            "all",
            "Land_House",
            target.to_str().expect("utf-8"),
        ],
    );
    let first = world.home.join("house-storey-1.svg");
    let second = world.home.join("house-storey-2.svg");
    assert_eq!(
        out,
        format!(
            "{HOUSE_STOREYS}Wrote:      {} (storey 1, cut 1.30 m)\n\
             Wrote:      {} (storey 2, cut 3.70 m)\n",
            first.display(),
            second.display()
        )
    );
    assert!(!target.exists(), "the target itself is not written");
    let first = svg(fs::read(&first).expect("storey 1"));
    let second = svg(fs::read(&second).expect("storey 2"));
    assert_ne!(first, second);
    // the inner door is at 0.1 to 2.1 m: only the ground storey shows it
    assert!(first.contains("class=\"inner\""));
    assert!(!second.contains("class=\"inner\""));
    // the same plan as without --cut all
    assert_eq!(
        first.as_bytes(),
        world.plan("Land_House", "plain.svg", &[]).0
    );
}

#[test]
fn no_geometry_lod_is_an_error() {
    let world = World::new();
    let target = world.home.join("chair.svg");
    let path = target.to_str().expect("utf-8");
    let err = world.plan_error(&["dz/x/chair.p3d", path]);
    assert!(
        err.contains("dz\\x\\chair.p3d has no Geometry LOD, so it has no plan"),
        "{err}"
    );
    assert!(!target.exists());
}

#[test]
fn an_unknown_name_and_a_name_of_two_models_are_errors() {
    let world = World::houses();
    let target = world.home.join("out.svg");
    let path = target.to_str().expect("utf-8");
    for (name, reason) in [
        ("Land_Nothing", "dayzmake model find"),
        (
            "Twin",
            "names several classes; give one of CfgWeapons/Twin, CfgMagazines/Twin",
        ),
        ("Land_Broken", "dz\\x\\broken.p3d: "),
    ] {
        let err = world.plan_error(&[name, path]);
        assert!(err.contains(reason), "{name}: {err}");
        assert!(!target.exists());
    }
    // one of the two classes of the name
    world.plan("CfgWeapons/Twin", "twin.svg", &[]);
}

#[test]
fn another_extension_is_an_error() {
    let world = World::new();
    for name in ["plan.jpg", "plan", "plan.svg.bak"] {
        // checked before anything is read
        let (code, _, err) = world.run(&["model", "plan", "Land_Gate", name]);
        assert_ne!(code, 0, "{name}");
        assert!(err.contains("the target must end in .svg or .png"), "{err}");
        assert!(!world.home.join(name).exists());
    }
    assert!(!world.cache.exists());
}

#[test]
fn size_with_svg_is_an_error() {
    let world = World::new();
    for option in [["--size", "200"], ["--background", "dark"]] {
        let err = world.plan_error(&[option[0], option[1], "Land_Gate", "plan.svg"]);
        assert!(
            err.contains("the size and the background are for a .png target only"),
            "{err}"
        );
        assert!(!world.home.join("plan.svg").exists());
    }
    for (option, value, message) in [
        (
            "--size",
            "10",
            "the size must be 64 to 4096 pixels, not \"10\"",
        ),
        (
            "--background",
            "red",
            "the background must be light or dark, not \"red\"",
        ),
    ] {
        let err = world.plan_error(&[option, value, "Land_Gate", "plan.png"]);
        assert!(err.contains(message), "{err}");
    }
    assert!(!world.cache.exists());
}

#[test]
fn a_bad_cut_is_an_error() {
    let world = World::new();
    for cut in ["abc", "NaN", "inf", "1000.5", "-1001"] {
        let err = world.plan_error(&["--cut", cut, "Land_Gate", "plan.svg"]);
        let message = format!(
            "the cut must be \"all\" or a number of metres from -1000 to 1000, not \"{cut}\""
        );
        assert!(err.contains(&message), "{err}");
    }
    assert!(!world.cache.exists());
    world.plan("Land_Gate", "plan.svg", &["--cut", "1000"]);
}

#[test]
fn an_existing_plan_needs_force() {
    let world = World::houses();
    let target = world.home.join("old.svg");
    fs::write(&target, b"old").expect("write");
    let path = target.to_str().expect("utf-8");
    let err = world.plan_error(&["Land_House", path]);
    assert!(err.contains("already exists. Use --force"), "{err}");
    // an error leaves the old file whole
    world.plan_error(&["-f", "dz/x/chair.p3d", path]);
    assert_eq!(fs::read(&target).expect("read"), b"old");
    world.model("plan", &["-f", "Land_House", path]);
    svg(fs::read(&target).expect("read"));
}

/// An MLOD model with three proxies, and the same model as `binarize.exe` writes it (see
/// `tests/fixtures/bi/README.md`).
const PROXY_MLOD: &[u8] = include_bytes!("fixtures/bi/binarize/proxy/t22/model.p3d");

#[test]
fn info_shows_the_ways_into_a_building() {
    let world = World::houses();
    let out = world.model("info", &["Land_House"]);
    // a door in the south wall, an opening to the north and two doors between the rooms
    assert!(out.contains("Doors ("), "{out}");
    assert!(
        out.contains(
            "            positions in metres from the author's zero, along the axes of the model file; \
             a direction points out of the building; a way in leads to a floor\n"
        ),
        "{out}"
    );
    assert!(
        out.contains("  door  x 0.00  z -3.00  dir (0.00, -1.00)  width 1.00 m  sill 0.10 m\n"),
        "{out}"
    );
    assert!(out.contains("  opening  "), "{out}");
    assert!(out.contains("  inner-door  "), "{out}");
    assert!(out.contains("  across x"), "{out}");
    let json = world.json("info", &["Land_House"]);
    let doors = &json["entries"][0]["doors"];
    assert_eq!(doors["zero"], "author");
    assert_eq!(doors["axes"], "file");
    assert_eq!(doors["enterable"], true);
    let items = doors["items"].as_array().expect("items");
    let kinds: Vec<&str> = items
        .iter()
        .map(|door| door["kind"].as_str().expect("kind"))
        .collect();
    assert!(kinds.contains(&"door"), "{kinds:?}");
    assert!(kinds.contains(&"opening"), "{kinds:?}");
    assert!(kinds.contains(&"inner-door"), "{kinds:?}");
    let first = &items[0];
    assert_eq!(first["steps"], false);
    assert_eq!(first["z"], -3.0);
    assert_eq!(first["width"], 1.0);
    // the building finder works in f64 on the f32 points of the file
    assert!((first["sill"].as_f64().expect("sill") - 0.1).abs() < 1e-6);
    assert_eq!(first["dir"]["z"], -1.0);
    // an inner door has a top and no steps
    let inner = items
        .iter()
        .find(|door| door["kind"] == "inner-door")
        .expect("an inner door");
    assert!(inner["top"].as_f64().expect("a top") > 1.0, "{inner}");
    assert_eq!(inner["steps"], serde_json::Value::Null);
}

#[test]
fn info_at_places_the_doors_in_the_world() {
    let world = World::houses();
    let json = world.json(
        "info",
        &["--at", "1000,50,300", "--yaw", "90", "Land_House"],
    );
    let door = &json["entries"][0]["doors"]["items"][0];
    let place = &door["world"];
    let close =
        |got: &serde_json::Value, want: f64| (got.as_f64().expect("a number") - want).abs() < 1e-3;
    // 90 degrees takes +x to -z: the door of the south wall is at x 0, z -3, with its sill at 0.1 m.
    // The centre of binarize.exe is 1.1 m over the author's zero and 0.45 m behind it in z.
    assert!(close(&place["at"]["x"], 1000.0 - 3.0 + 0.45), "{place}");
    assert!(close(&place["at"]["y"], 50.0 + 0.1 - 1.1), "{place}");
    assert!(close(&place["at"]["z"], 300.0), "{place}");
    // its direction out of the building turns as well
    assert!(close(&place["dir"]["z"], 0.0), "{place}");
    assert!(close(&place["dir"]["x"], -1.0), "{place}");
    // the text gives the place of each door
    let out = world.model(
        "info",
        &["--at", "1000,50,300", "--yaw", "90", "Land_House"],
    );
    assert!(
        out.contains("sill 0.10 m  at (997.45, 49.00, 300.00)"),
        "{out}"
    );
}

#[test]
fn info_gives_the_doors_the_zero_and_the_axes_of_the_answer() {
    let world = World::houses();
    // the model of this class is an MLOD file, and the class is turned
    let turned = world.json("info", &["Land_House_Turned"]);
    let doors = &turned["entries"][0]["doors"];
    assert_eq!(doors["axes"], "game");
    assert_eq!(doors["zero"], "author");
    let first = &doors["items"][0];
    assert_eq!(first["z"], 3.0, "the game turns x and z");
    assert_eq!(first["dir"]["z"], 1.0);
    // the answer says so, before the list
    let out = world.model("info", &["Land_House_Turned"]);
    assert!(
        out.contains("along the axes of the game; a direction points out of the building"),
        "{out}"
    );
    assert!(
        out.contains("Turned:     placed by class name, the game turns it by 180 degrees"),
        "{out}"
    );
}

#[test]
fn info_at_places_the_values_in_the_world() {
    let world = World::new();
    write(&world.home.join("axis.p3d"), &odol_axis());
    let out = world.model("info", &["--at", "1000,50,300", "--yaw", "90", "axis.p3d"]);
    assert!(
        out.contains(
            "World:      at (1000.00, 50.00, 300.00), yaw 90.00 degrees clockwise seen from above\n"
        ),
        "{out}"
    );
    assert!(
        out.contains("            a value v of this answer is at at + yaw(v)\n"),
        "{out}"
    );
    assert!(out.contains(" at (1003.00, 50.50, 299.75)"), "{out}");
    let json = world.json("info", &["--at", "1000,50,300", "--yaw", "90", "axis.p3d"]);
    let entry = &json["entries"][0];
    let placement = &entry["world"];
    assert_eq!(placement["yaw"], 90.0);
    assert_eq!(
        placement["at"],
        serde_json::json!({"x": 1000.0, "y": 50.0, "z": 300.0})
    );
    // a binarized model stores its centre, so the position is the zero of the answer
    assert_eq!(
        placement["offset"],
        serde_json::json!({"x": 0.0, "y": 0.0, "z": 0.0})
    );
    // 90 degrees clockwise seen from above takes +x to -z
    let point = &entry["memory_points"][0];
    let value = &point["points"][0];
    let place = &point["world"][0];
    let (x, y, z) = (
        value["x"].as_f64().expect("x"),
        value["y"].as_f64().expect("y"),
        value["z"].as_f64().expect("z"),
    );
    let close =
        |got: &serde_json::Value, want: f64| (got.as_f64().expect("a number") - want).abs() < 1e-4;
    assert!(close(&place["x"], 1000.0 + z), "{place}");
    assert!(close(&place["y"], 50.0 + y), "{place}");
    assert!(close(&place["z"], 300.0 - x), "{place}");
}

#[test]
fn info_at_subtracts_the_centre_that_binarize_gives_an_mlod_model() {
    let world = World::new();
    write(&world.home.join("axis.p3d"), &mlod_axis());
    let json = world.json("info", &["--at", "1,2,3", "axis.p3d"]);
    let entry = &json["entries"][0];
    // the model has the points (0.25, 0.5, 3) and (0.25, 1.5, 3), so binarize.exe puts the centre
    // at (0.25, 1, 3)
    assert_eq!(
        entry["binarized_center"],
        serde_json::json!({"x": 0.25, "y": 1.0, "z": 3.0})
    );
    assert_eq!(
        entry["world"]["offset"],
        serde_json::json!({"x": -0.25, "y": -1.0, "z": -3.0})
    );
    // a yaw of 0 puts the value and the offset at the position: the first point is (1, 1.5, 3)
    let place = &entry["memory_points"][0]["world"][0];
    let close =
        |got: &serde_json::Value, want: f64| (got.as_f64().expect("a number") - want).abs() < 1e-4;
    assert!(close(&place["x"], 1.0), "{place}");
    assert!(close(&place["y"], 1.5), "{place}");
    assert!(close(&place["z"], 3.0), "{place}");
}

#[test]
fn info_without_at_has_no_world() {
    let world = World::houses();
    let json = world.json("info", &["Land_House"]);
    let entry = &json["entries"][0];
    assert_eq!(entry["world"], serde_json::Value::Null);
    assert_eq!(entry["doors"]["items"][0]["world"], serde_json::Value::Null);
    assert_eq!(entry["memory_points"][0]["world"], serde_json::Value::Null);
    let out = world.model("info", &["Land_House"]);
    assert!(!out.contains("World:"), "{out}");
    assert!(!out.contains(" at ("), "{out}");
}

#[test]
fn a_yaw_without_at_and_a_value_that_is_no_number_are_errors() {
    let world = World::houses();
    let game = world.game.to_str().expect("utf-8");
    for (args, message) in [
        (
            vec!["model", "info", "--dayz", game, "--yaw", "90", "Land_House"],
            "--yaw needs --at",
        ),
        (
            vec!["model", "info", "--dayz", game, "--at", "1,2", "Land_House"],
            "--at must be three numbers x,y,z in metres",
        ),
        (
            vec![
                "model",
                "info",
                "--dayz",
                game,
                "--at",
                "1,2,nan",
                "Land_House",
            ],
            "--at must be three numbers",
        ),
        (
            vec![
                "model",
                "info",
                "--dayz",
                game,
                "--at",
                "1,2,3",
                "--yaw",
                "half",
                "Land_House",
            ],
            "--yaw must be a number of degrees",
        ),
    ] {
        let (code, out, err) = world.run(&args);
        assert_ne!(code, 0, "{out}{err}");
        assert!(err.contains(message), "{err}");
    }
}

#[test]
fn only_shows_the_sections_that_it_names() {
    let world = World::houses();
    let out = world.model("info", &["--only", "doors", "Land_House"]);
    // the header stays
    assert!(out.contains("Class:      Land_House"), "{out}");
    assert!(out.contains("Collision:  W 10.20"), "{out}");
    assert!(out.contains("Origin:     "), "{out}");
    assert!(out.contains("Doors ("), "{out}");
    for left_out in ["Ground:", "To place:", "Memory points", "Animations"] {
        assert!(!out.contains(left_out), "{left_out} in {out}");
    }
    let json = world.json("info", &["--only", "doors", "Land_House"]);
    let entry = &json["entries"][0];
    assert!(entry["doors"].is_object(), "{entry}");
    for left_out in ["ground", "placement", "memory_points", "animations"] {
        assert_eq!(entry[left_out], serde_json::Value::Null, "{left_out}");
    }
    // the header fields are always there
    assert!(entry["collision"].is_object(), "{entry}");
    assert!(entry["binarized_center"].is_object(), "{entry}");
    // a name that is no section is an error that lists the sections
    let (code, _, err) = world.run(&[
        "model",
        "info",
        "--dayz",
        world.game.to_str().expect("utf-8"),
        "--only",
        "door",
        "Land_House",
    ]);
    assert_ne!(code, 0);
    assert!(err.contains("\"door\" is not a section"), "{err}");
    assert!(err.contains("proxy-placements"), "{err}");
}

#[test]
fn only_slots_and_seats_filter_the_proxies() {
    let world = World::new();
    write(
        &world.game.join("Addons/more.pbo"),
        &support::raw_pbo(
            &[(
                "rack.p3d",
                &with_proxy("\\dz\\x\\slot.p3d", [2.0, 0.0, 0.0]),
            )],
            &[("prefix", "dz\\y")],
        ),
    );
    // the rack has one proxy, an attachment slot
    let slots = world.model("info", &["--only", "slots", "dz/y/rack"]);
    assert!(slots.contains("Proxies (1):\n"), "{slots}");
    assert!(
        slots.contains("dz\\x\\slot.p3d (attachment slot)"),
        "{slots}"
    );
    let seats = world.model("info", &["--only", "seats", "dz/y/rack"]);
    assert!(!seats.contains("Proxies"), "{seats}");
    // the table has one proxy, a fixed part
    let fixed = world.model("info", &["--only", "proxies", "Land_Table"]);
    assert!(
        fixed.contains("Proxies (1):\n  dz\\x\\chair.p3d\n"),
        "{fixed}"
    );
    let none = world.model("info", &["--only", "slots", "Land_Table"]);
    assert!(!none.contains("Proxies"), "{none}");
}

#[test]
fn info_shows_the_place_and_the_directions_of_each_proxy() {
    let world = World::new();
    write(&world.home.join("t22.p3d"), PROXY_MLOD);
    let out = world.model("info", &["t22.p3d"]);
    assert!(out.contains("Proxy places (3):\n"), "{out}");
    assert!(
        out.contains(
            "            positions and directions in the axes of the model file, as model edit \
             --move-proxy and --turn-proxy take them\n"
        ),
        "{out}"
    );
    assert!(out.contains("  proxy:t22\\a.001  "), "{out}");
    let json = world.json("info", &["t22.p3d"]);
    let places = json["entries"][0]["proxy_placements"]["items"]
        .as_array()
        .expect("items");
    assert_eq!(places.len(), 3, "{places:?}");
    let first = &places[0];
    assert_eq!(first["selection"], "proxy:t22\\a.001");
    assert_eq!(first["model"], "t22\\a");
    assert_eq!(first["lods"][0]["index"], 0);
    assert_eq!(first["lods"][0]["name"], "Resolution 1");
    assert!(first["forward"]["z"].is_number(), "{first}");
    assert!(first["up"]["y"].is_number(), "{first}");
}

/// The values of the proxy list are the ones that `model edit --move-proxy` and `--turn-proxy` take: an edit
/// with them gives the same model again.
#[test]
fn the_place_of_a_proxy_round_trips_through_model_edit() {
    let world = World::new();
    write(&world.home.join("t22.p3d"), PROXY_MLOD);
    let json = world.json("info", &["t22.p3d"]);
    let place = &json["entries"][0]["proxy_placements"]["items"][0];
    let number =
        |value: &serde_json::Value, key: &str| value[key].as_f64().expect("a number").to_string();
    let position = format!(
        "{},{},{}",
        number(&place["position"], "x"),
        number(&place["position"], "y"),
        number(&place["position"], "z")
    );
    let directions = format!(
        "{},{},{};{},{},{}",
        number(&place["forward"], "x"),
        number(&place["forward"], "y"),
        number(&place["forward"], "z"),
        number(&place["up"], "x"),
        number(&place["up"], "y"),
        number(&place["up"], "z")
    );
    let name = place["selection"].as_str().expect("a selection");
    let (code, out, err) = world.run(&[
        "model",
        "edit",
        "--move-proxy",
        &format!("{name}={position}"),
        "--turn-proxy",
        &format!("{name}={directions}"),
        "t22.p3d",
        "moved.p3d",
    ]);
    assert_eq!(code, 0, "{out}{err}");
    let after = world.json("info", &["moved.p3d"]);
    let moved = &after["entries"][0]["proxy_placements"]["items"][0];
    assert_eq!(moved["position"], place["position"], "{moved}");
    assert_eq!(moved["forward"], place["forward"], "{moved}");
    assert_eq!(moved["up"], place["up"], "{moved}");
    // and the model keeps every proxy in every LOD
    assert_eq!(
        after["entries"][0]["proxy_placements"]["items"]
            .as_array()
            .expect("items")
            .len(),
        3
    );
}

#[test]
fn info_says_why_a_model_has_no_doors() {
    let world = World::houses();
    // a house that is only 1 m high is no building
    let low = house::model(
        &[house::Block([-5.0, 0.0, -3.0], [5.0, 1.0, 3.0])],
        &[],
        &[],
    );
    write(&world.home.join("low.p3d"), &house_mlod::mlod(&low));
    let out = world.model("info", &["low.p3d"]);
    assert!(out.contains(NO_BUILDING), "{out}");
    let json = world.json("info", &["low.p3d"]);
    let doors = &json["entries"][0]["doors"];
    assert_eq!(doors["items"], serde_json::Value::Array(Vec::new()));
    assert_eq!(
        doors["notes"][0].as_str().expect("a note"),
        NO_BUILDING.trim_end()
    );
    // a model without a Geometry LOD has no doors either
    write(
        &world.home.join("raw.p3d"),
        &house_mlod::mlod(&house::model(&[], &[], &[])),
    );
    let out = world.model("info", &["raw.p3d"]);
    assert!(out.contains(NO_COMPONENTS), "{out}");
}

#[test]
fn info_lists_the_properties_of_a_model() {
    let world = World::new();
    let out = world.model("info", &["Land_Gate"]);
    assert!(
        out.contains("Properties (1):\n  placement  slopelandcontact\n"),
        "{out}"
    );
    let json = world.json("info", &["Land_Gate"]);
    let properties = json["entries"][0]["properties"]
        .as_array()
        .expect("properties")
        .clone();
    assert!(!properties.is_empty(), "{properties:?}");
    for property in &properties {
        assert!(property["name"].is_string(), "{property}");
        assert!(property["value"].is_string(), "{property}");
    }
    // a model without a property has no such list
    let world = World::houses();
    let out = world.model("info", &["--only", "properties", "Land_House"]);
    assert!(!out.contains("Properties"), "{out}");
}

/// The proxies that `--only` asks for are the ones that `--max` counts and cuts, in the text and in the JSON.
#[test]
fn only_slots_counts_the_slots_before_the_cut() {
    let world = World::new();
    write(
        &world.game.join("Addons/proxies.pbo"),
        &support::raw_pbo(&[("bones.p3d", PROXY_MLOD)], &[("prefix", "dz\\z")]),
    );
    // the model has three proxies, and only the second of them is an attachment slot
    let all = world.model("info", &["dz/z/bones"]);
    assert!(all.contains("Proxies (3):\n"), "{all}");
    assert!(
        all.contains("  t22\\a.p3d\n  t22\\b.p3d (attachment slot)\n  t22\\c.p3d\n"),
        "{all}"
    );
    let slots = world.model("info", &["--only", "slots", "dz/z/bones"]);
    assert!(slots.contains("Proxies (1):\n"), "{slots}");
    assert!(slots.contains("t22\\b.p3d (attachment slot)"), "{slots}");
    assert!(!slots.contains("t22\\a"), "{slots}");
    // the cut comes after the filter, so the slot is still there although a fixed proxy comes first
    let cut = world.model("info", &["--only", "slots", "--max", "1", "dz/z/bones"]);
    assert!(cut.contains("Proxies (1):\n"), "{cut}");
    assert!(cut.contains("t22\\b"), "{cut}");
    assert!(!cut.contains("more"), "{cut}");
    // the seats alone are none of them
    let seats = world.model("info", &["--only", "seats", "dz/z/bones"]);
    assert!(!seats.contains("Proxies"), "{seats}");
    // the JSON holds the slots alone as well
    let json = world.json("info", &["--only", "slots", "dz/z/bones"]);
    let proxies = json["entries"][0]["proxies"].as_array().expect("proxies");
    assert_eq!(proxies.len(), 1, "{proxies:?}");
    assert_eq!(proxies[0]["model"], "t22\\b.p3d");
    assert_eq!(proxies[0]["slot"], true);
}

/// `--max` shows the number of the list before the cut, and says how many it left out.
#[test]
fn max_says_how_many_proxies_it_left_out() {
    let world = World::new();
    write(&world.home.join("t22.p3d"), PROXY_MLOD);
    let out = world.model("info", &["--max", "1", "t22.p3d"]);
    assert!(out.contains("Proxies (3):\n"), "{out}");
    assert!(out.contains("  ... 2 more (raise --max)\n"), "{out}");
    let json = world.json("info", &["--max", "1", "t22.p3d"]);
    let entry = &json["entries"][0];
    assert_eq!(entry["proxies"].as_array().expect("proxies").len(), 1);
    // the proxies and their places are cut, so the answer names both
    assert!(entry["truncated"].as_u64().expect("count") >= 2, "{entry}");
}

/// `--at` cuts the places of the points with the points.
#[test]
fn info_at_cuts_the_places_of_the_points_that_max_cuts() {
    let world = World::new();
    write(&world.home.join("axis.p3d"), &mlod_axis());
    let json = world.json("info", &["--at", "1,2,3", "--max", "1", "axis.p3d"]);
    let point = &json["entries"][0]["memory_points"][0];
    assert_eq!(point["points"].as_array().expect("points").len(), 1);
    assert_eq!(
        point["world"].as_array().expect("places").len(),
        1,
        "{point}"
    );
    let text = world.model("info", &["--at", "1,2,3", "--max", "1", "axis.p3d"]);
    assert!(
        text.contains(
            "  door_axis  (0.25, 0.50, 3.00) at (1.00, 1.50, 3.00) ... 1 more (raise --max)\n"
        ),
        "{text}"
    );
}

/// A turned class gives the centre that `binarize.exe` computes the sign of the game, like its values.
#[test]
fn info_at_gives_a_turned_class_the_centre_of_the_game() {
    let world = World::houses();
    let plain = world.json("info", &["--at", "0,0,0", "Land_House"]);
    let turned = world.json("info", &["--at", "0,0,0", "Land_House_Turned"]);
    let centre = &plain["entries"][0]["binarized_center"];
    let behind = centre["z"].as_f64().expect("z");
    // the test would not tell a turn of the centre from none without a centre that is not at the zero
    assert!(behind.abs() > 0.1, "{centre}");
    assert_eq!(
        turned["entries"][0]["binarized_center"],
        serde_json::json!({"x": -centre["x"].as_f64().expect("x"), "y": centre["y"].as_f64().expect("y"), "z": -behind})
    );
    let place = |answer: &serde_json::Value| {
        let at = &answer["entries"][0]["doors"]["items"][0]["world"]["at"];
        (
            at["x"].as_f64().expect("x"),
            at["y"].as_f64().expect("y"),
            at["z"].as_f64().expect("z"),
        )
    };
    let (px, py, pz) = place(&plain);
    let (tx, ty, tz) = place(&turned);
    // the place of a door is the value with the offset, so the turn of the centre makes it the mirror of the place
    // of the class that is not turned: about the position
    assert!((px + tx).abs() < 1e-3, "x {px} {tx}");
    assert!((py - ty).abs() < 1e-3, "y {py} {ty}");
    assert!((pz + tz).abs() < 1e-3, "z {pz} {tz}");
}

/// `--only` can name its sections in more than one value, and they add up.
#[test]
fn only_can_be_given_more_than_once() {
    let world = World::houses();
    let once = world.model("info", &["--only", "doors,ground", "Land_House"]);
    let twice = world.model(
        "info",
        &["--only", "doors", "--only", "ground", "Land_House"],
    );
    assert_eq!(once, twice);
    assert!(twice.contains("Doors ("), "{twice}");
    assert!(twice.contains("Ground:"), "{twice}");
    assert!(!twice.contains("Animations"), "{twice}");
    // a name of any of the values is checked
    let (code, _, err) = world.run(&[
        "model",
        "info",
        "--dayz",
        world.game.to_str().expect("utf-8"),
        "--only",
        "doors",
        "--only",
        "door",
        "Land_House",
    ]);
    assert_ne!(code, 0);
    assert!(err.contains("\"door\" is not a section"), "{err}");
}

/// A LOD of a binarized model whose mesh does not read says so, and the places of the other LODs stay.
#[test]
fn info_says_which_lods_of_a_model_it_does_not_read() {
    let world = World::new();
    let both = Mesh {
        positions: &[[0.0; 3], [1.0; 3], [9.0; 3]],
        faces: &[&[0, 1, 1], &[2, 2, 2]],
        selections: &[("proxy:x.001", &[2])],
        proxy: Some((
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 0.0, 0.0],
            0,
        )),
        proxy_model: Some("\\dz\\x\\chair.p3d"),
        properties: Some(&[]),
        ..Mesh::default()
    };
    // the position table of the second LOD announces more vertices than the reader accepts
    let broken = Mesh {
        position_count: Some(0x00FF_FFFF),
        ..both
    };
    let knobs = Knobs {
        empty_class_damage: true,
        ..Knobs::default()
    };
    write(
        &world.home.join("half.p3d"),
        &build_lods_with(knobs, &[(1.0, both), (2.0, broken)]),
    );
    let out = world.model("info", &["half.p3d"]);
    // the place of the proxy of the first LOD is there, and the line says why the second is not
    assert!(out.contains("Proxy places (1):"), "{out}");
    assert!(out.contains("  proxy:x.001  (2.00, 0.00, 0.00)  "), "{out}");
    assert!(out.contains("not every LOD was read"), "{out}");
    assert!(out.contains("Resolution 2 LOD:"), "{out}");
    let json = world.json("info", &["half.p3d"]);
    let places = &json["entries"][0]["proxy_placements"];
    assert_eq!(places["items"].as_array().expect("items").len(), 1);
    let note = places["note"].as_str().expect("a note");
    assert!(note.contains("not every LOD was read"), "{note}");
    assert!(note.contains("Resolution 2 LOD:"), "{note}");
}
