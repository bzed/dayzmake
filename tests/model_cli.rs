//! `dayzmake model info` and `dayzmake model find`: the size, the ground and the placement of models.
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
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

#[path = "../crates/dayzmake-core/tests/support/odol_builder.rs"]
mod odol_builder;
#[path = "../crates/dayzmake-core/tests/support/mod.rs"]
mod support;

use odol_builder::{Knobs, Mesh, build_lods_with};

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
Animations (2):
  turn  (source door)
  vanish  (source hide)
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
fn an_mlod_model_has_no_placement_line() {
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
    assert!(!out.contains("To place:"), "{out}");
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
