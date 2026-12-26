//! `dayzmake model sheet` and the folder of a sheet.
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

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use dayzmake::sheet::{GeneratedFile, Manifest, Store};
use dayzmake_core::p3d::P3D;
use sha1::{Digest, Sha1};

#[path = "../crates/dayzmake-core/tests/support/house.rs"]
#[expect(clippy::unwrap_used, reason = "helpers of the tests")]
mod house;
#[path = "../crates/dayzmake-core/tests/support/house_mlod.rs"]
mod house_mlod;
#[path = "../crates/dayzmake-core/tests/support/mod.rs"]
mod support;

const CONFIG: &str = r#"
class CfgPatches { class S_Patch { requiredAddons[] = {}; }; };
class CfgVehicles {
    class House { scope = 0; };
    class Land_A: House { scope = 2; model = "\dz\structures\res\a.p3d"; };
    class Land_B: House { scope = 2; model = "\dz\structures\res\b.p3d"; };
    class Land_Crate { scope = 2; model = "\dz\gear\crate.p3d"; };
};
"#;

/// The synthetic house, stretched by `scale`, with a visual LOD that has `texture`.
fn model(scale: f32, texture: &str) -> Vec<u8> {
    let mut p3d =
        P3D::read(&mut std::io::Cursor::new(house_mlod::mlod(&house::house()))).expect("own MLOD");
    for lod in &mut p3d.lods {
        for point in &mut lod.points {
            point.coords.0 *= scale;
        }
    }
    let mut visual = p3d.lods[0].clone();
    visual.resolution = 1.0;
    visual.taggs.clear();
    for face in &mut visual.faces {
        face.texture = texture.to_string();
    }
    p3d.lods.insert(0, visual);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).expect("write MLOD");
    bytes
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
}

/// All files below `dir` by their `/`-separated path. A symbolic link is not followed.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).expect("read_dir") {
            let path = entry.expect("entry").path();
            let kind = fs::symlink_metadata(&path).expect("metadata").file_type();
            if kind.is_dir() {
                walk(root, &path, found);
                continue;
            }
            let name = path.strip_prefix(root).expect("below").to_string_lossy();
            let bytes = if kind.is_symlink() {
                b"(link)".to_vec()
            } else {
                fs::read(&path).expect("read")
            };
            found.insert(name.into_owned(), bytes);
        }
    }
    let mut found = BTreeMap::new();
    if dir.is_dir() {
        walk(dir, dir, &mut found);
    }
    found
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|b| [b >> 4, b & 15])
        .map(|digit| char::from_digit(digit.into(), 16).expect("digit"))
        .collect()
}

/// The manifest of `out`, checked against the files: each one is there with this size and hash, and no other file
/// is in the folder.
fn manifest(out: &Path) -> Manifest {
    let mut found = files(out);
    let text = found.remove("sheet.json").expect("sheet.json");
    let manifest: Manifest = serde_json::from_slice(&text).expect("manifest");
    let listed: Vec<&String> = manifest.files.keys().collect();
    assert_eq!(listed, found.keys().collect::<Vec<_>>());
    for (path, bytes) in &found {
        let file = &manifest.files[path];
        assert_eq!(file.size, bytes.len() as u64, "{path}");
        assert_eq!(file.sha1, hex(&Sha1::digest(bytes)), "{path}");
        assert!(!file.content_type.is_empty(), "{path}");
    }
    manifest
}

fn pages_of(manifest: &Manifest) -> Vec<&str> {
    let pages = manifest.files.keys().filter_map(|p| p.strip_prefix("m/"));
    pages.filter_map(|p| p.split('_').next()).collect()
}

fn count(manifest: &Manifest, folder: &str) -> usize {
    let below = manifest.files.keys().filter(|p| p.starts_with(folder));
    below.count()
}

struct World {
    tmp: tempfile::TempDir,
    game: PathBuf,
    cache: PathBuf,
    home: PathBuf,
}

impl World {
    fn new() -> World {
        World::with_texture("")
    }

    fn with_texture(texture: &str) -> World {
        let tmp = tempfile::tempdir().expect("tmp");
        let game = tmp.path().join("game");
        let cache = tmp.path().join("cache");
        let home = tmp.path().join("home-zq7user");
        fs::create_dir_all(&home).expect("home");
        write(
            &game.join("dta/scripts.pbo"),
            &support::raw_pbo(&[("3_Game/a.c", b"class A {}\n")], &[("prefix", "scripts")]),
        );
        write(
            &game.join("Addons/config.pbo"),
            &support::raw_pbo(
                &[("config.cpp", CONFIG.as_bytes())],
                &[("prefix", "dz\\config")],
            ),
        );
        write(
            &game.join("Addons/structures.pbo"),
            &support::raw_pbo(
                &[
                    ("a.p3d", &model(1.0, texture)),
                    ("b.p3d", &model(1.25, texture)),
                ],
                &[("prefix", "dz\\structures\\res")],
            ),
        );
        write(
            &game.join("Addons/gear.pbo"),
            &support::raw_pbo(
                &[("crate.p3d", &model(0.5, texture))],
                &[("prefix", "dz\\gear")],
            ),
        );
        World {
            tmp,
            game,
            cache,
            home,
        }
    }

    fn out(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    /// `model sheet --dayz <game> <args> <folder> <names>`.
    fn sheet(&self, args: &[&str], out: &Path, names: &[&str]) -> (i32, String, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dayzmake"));
        command
            .args(["model", "sheet", "--dayz"])
            .arg(&self.game)
            .args(args)
            .arg(out)
            .args(names)
            .env("STEAM_ROOT", self.tmp.path().join("nosteam"))
            .env("DAYZMAKE_CACHE", &self.cache)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join("config"))
            .env("XDG_CACHE_HOME", self.home.join("cache"))
            .env("XDG_DATA_HOME", self.home.join("data"))
            .current_dir(&self.home);
        let output = command.output().expect("run");
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }

    fn made(&self, args: &[&str], out: &Path, names: &[&str]) -> Manifest {
        let (code, stdout, stderr) = self.sheet(args, out, names);
        assert_eq!(code, 0, "{stdout}{stderr}");
        manifest(out)
    }

    /// The call fails, and nothing below `out` changes. Returns the message.
    fn refused(&self, args: &[&str], out: &Path, names: &[&str]) -> String {
        let before = files(out);
        let (code, stdout, stderr) = self.sheet(args, out, names);
        assert_ne!(code, 0, "{stdout}{stderr}");
        assert_eq!(files(out), before);
        stderr
    }

    /// The inodes of the lists of the picture cache.
    fn lists(&self) -> BTreeMap<PathBuf, u64> {
        let mut found = BTreeMap::new();
        for folder in fs::read_dir(self.cache.join("sheet")).expect("picture folders") {
            for entry in fs::read_dir(folder.expect("entry").path()).expect("folder") {
                let path = entry.expect("entry").path();
                if path.extension().is_some_and(|e| e == "json") {
                    let inode = fs::metadata(&path).expect("metadata").ino();
                    found.insert(path, inode);
                }
            }
        }
        found
    }
}

#[test]
fn a_sheet_of_the_buildings() {
    let world = World::new();
    let out = world.out("sheet");
    let (code, stdout, stderr) = world.sheet(&[], &out, &[]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("2 models"), "{stdout}");
    let manifest = manifest(&out);
    assert_eq!(pages_of(&manifest), ["a", "b"]);
    assert!(manifest.files.contains_key("index.html"));
    assert_eq!(
        manifest.files["index.html"].content_type,
        "text/html; charset=utf-8"
    );
    assert_eq!(count(&manifest, "plan/"), 2);
    assert!(count(&manifest, "img/") >= 6);
    assert!(
        manifest
            .files
            .iter()
            .filter(|(path, _)| path.starts_with("img/"))
            .all(|(_, file)| file.content_type == "image/webp")
    );
    let index = fs::read_to_string(out.join("index.html")).expect("index");
    assert!(index.contains("Game stable build unknown"), "{index}");
    assert!(index.contains("Building models"), "{index}");
}

#[test]
fn names_select_exactly_these_models() {
    let world = World::new();
    let manifest = world.made(&[], &world.out("one"), &["Land_Crate"]);
    assert_eq!(pages_of(&manifest), ["crate"]);
    let manifest = world.made(&[], &world.out("two"), &["Land_B", r"gear\\crate"]);
    assert_eq!(pages_of(&manifest), ["b", "crate"]);
    let manifest = world.made(&["--all"], &world.out("all"), &[]);
    assert_eq!(pages_of(&manifest), ["a", "b", "crate"]);
    // one folder of pictures for each selection
    assert_eq!(
        fs::read_dir(world.cache.join("sheet"))
            .expect("dir")
            .count(),
        3
    );
}

#[test]
fn all_with_a_name_is_an_error() {
    let world = World::new();
    let out = world.out("sheet");
    let stderr = world.refused(&["--all"], &out, &["Land_A"]);
    assert!(stderr.contains("--all"), "{stderr}");
    assert!(!out.exists());
    let stderr = world.refused(&[], &out, &["Land_Nothing"]);
    assert!(stderr.contains("Land_Nothing"), "{stderr}");
    assert!(!out.exists());
}

#[test]
fn a_bad_number_of_threads_is_an_error() {
    let world = World::new();
    let out = world.out("sheet");
    for threads in ["0", "x", "-1"] {
        let stderr = world.refused(&["--threads", threads], &out, &[]);
        assert!(stderr.contains("--threads"), "{stderr}");
    }
    assert!(!out.exists());
}

#[test]
fn a_folder_with_other_files_is_refused() {
    let world = World::new();
    let out = world.out("sheet");
    write(&out.join("note.txt"), b"mine");
    for args in [&[][..], &["-f"]] {
        let stderr = world.refused(args, &out, &[]);
        assert!(stderr.contains("sheet.json"), "{stderr}");
    }
    // a file is no folder
    let file = world.out("file");
    write(&file, b"mine");
    world.refused(&["-f"], &file, &[]);
    assert_eq!(fs::read(&file).expect("file"), b"mine");
    // an empty folder is fine
    let empty = world.out("empty");
    fs::create_dir(&empty).expect("mkdir");
    world.made(&[], &empty, &[]);
}

#[test]
fn an_old_sheet_needs_force() {
    let world = World::new();
    let out = world.out("sheet");
    let first = world.made(&[], &out, &[]);
    let stderr = world.refused(&[], &out, &[]);
    assert!(stderr.contains("-f"), "{stderr}");
    assert_eq!(world.made(&["-f"], &out, &[]), first);
}

#[test]
fn force_deletes_only_files_of_the_old_manifest() {
    let world = World::new();
    let out = world.out("sheet");
    let first = world.made(&[], &out, &[]);
    write(&out.join("own.txt"), b"mine");
    write(&out.join("m/own.html"), b"mine too");
    let (code, stdout, stderr) = world.sheet(&["-f"], &out, &["Land_Crate"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let left = files(&out);
    assert_eq!(left["own.txt"], b"mine");
    assert_eq!(left["m/own.html"], b"mine too");
    let second: Manifest = serde_json::from_slice(&left["sheet.json"]).expect("manifest");
    assert_eq!(pages_of(&second), ["crate"]);
    // the files of the sheet and the two of the user, and no file of the first sheet
    assert_eq!(left.len(), second.files.len() + 3);
    assert!(
        first
            .files
            .keys()
            .filter(|path| !second.files.contains_key(*path))
            .all(|path| !left.contains_key(path))
    );
    // a folder without a file is gone
    assert!(!out.join("g/house.html").exists());
}

#[test]
fn the_manifest_is_written_last() {
    let tmp = tempfile::tempdir().expect("tmp");
    let out = tmp.path().join("sheet");
    let page = |path: &str| GeneratedFile::new(path, path.as_bytes().to_vec(), "text/html");

    let mut store = Store::open(&out, false).expect("open");
    assert!(!out.exists(), "open changes nothing");
    store.write(page("index.html")).expect("write");
    store.write(page("m/a.html")).expect("write");
    assert!(!out.join("sheet.json").exists());
    let made = store.finish().expect("finish");
    assert_eq!(made, manifest(&out));

    // the old manifest goes before the first file of the next sheet
    let mut store = Store::open(&out, true).expect("open");
    assert!(out.join("sheet.json").exists(), "open changes nothing");
    store.write(page("m/b.html")).expect("write");
    assert!(!out.join("sheet.json").exists());
    drop(store);

    // an interrupted run is known again: it needs -f, and its files go
    let error = Store::open(&out, false).expect_err("needs force");
    assert!(error.to_string().contains("-f"), "{error}");
    let mut store = Store::open(&out, true).expect("open");
    store.write(page("index.html")).expect("write");
    let made = store.finish().expect("finish");
    assert_eq!(made, manifest(&out));
    assert_eq!(
        files(&out).keys().collect::<Vec<_>>(),
        ["index.html", "sheet.json"]
    );
}

#[test]
fn a_new_folder_of_an_interrupted_run_is_known() {
    let tmp = tempfile::tempdir().expect("tmp");
    let out = tmp.path().join("sheet");
    let mut store = Store::open(&out, false).expect("open");
    store
        .write(GeneratedFile::new("g/a.html", b"a".to_vec(), "text/html"))
        .expect("write");
    drop(store);
    assert!(Store::open(&out, false).is_err());
    let made = Store::open(&out, true)
        .expect("open")
        .finish()
        .expect("finish");
    assert!(made.files.is_empty());
    assert_eq!(files(&out).keys().collect::<Vec<_>>(), ["sheet.json"]);
}

#[test]
fn a_file_that_the_sheet_does_not_know_is_not_replaced() {
    let tmp = tempfile::tempdir().expect("tmp");
    let out = tmp.path().join("sheet");
    let store = Store::open(&out, false).expect("open");
    store.finish().expect("finish");
    write(&out.join("index.html"), b"mine");
    let mut store = Store::open(&out, true).expect("open");
    let new = GeneratedFile::new("index.html", b"new".to_vec(), "text/html");
    assert!(store.write(new).is_err());
    drop(store);
    // also not by the next run
    let store = Store::open(&out, true).expect("open");
    store.finish().expect("finish");
    assert_eq!(fs::read(out.join("index.html")).expect("read"), b"mine");
}

#[test]
fn a_path_that_leaves_the_folder_is_not_written() {
    let tmp = tempfile::tempdir().expect("tmp");
    let out = tmp.path().join("sheet");
    let mut store = Store::open(&out, false).expect("open");
    for path in [
        "../victim",
        "/victim",
        "a/../../victim",
        "a//b",
        "./a",
        "c:/victim",
        "a\\b",
        "",
        "sheet.json",
        "sheet.partial",
    ] {
        let file = GeneratedFile::new(path, b"x".to_vec(), "text/html");
        assert!(store.write(file).is_err(), "{path}");
    }
    assert!(!tmp.path().join("victim").exists());
}

/// A `sheet.json` that lists `path`.
fn listing(path: &str) -> String {
    let file = r#"{"size": 1, "sha1": "0000000000000000000000000000000000000000", "content_type": "text/html"}"#;
    format!(
        "{{\"files\": {{{}: {file}}}}}",
        serde_json::to_string(path).expect("JSON")
    )
}

#[test]
fn a_hostile_manifest_deletes_nothing() {
    let world = World::new();
    let victim = world.out("victim");
    write(&victim, b"theirs");
    write(&world.out("outside/a.html"), b"theirs");
    let out = world.out("sheet");
    let absolute = victim.to_str().expect("utf-8");
    for path in ["../victim", absolute, "a/../../victim", "c:\\victim"] {
        for name in ["sheet.json", "sheet.partial"] {
            let text = if name == "sheet.json" {
                listing(path)
            } else {
                format!("{path}\n")
            };
            write(&out.join(name), text.as_bytes());
            world.refused(&["-f"], &out, &[]);
            assert_eq!(fs::read(&victim).expect("victim"), b"theirs", "{path}");
            fs::remove_file(out.join(name)).expect("remove");
        }
    }
    // a folder of the sheet that is a link to a folder outside
    write(&out.join("sheet.json"), listing("g/a.html").as_bytes());
    symlink(world.out("outside"), out.join("g")).expect("link");
    let stderr = world.refused(&["-f"], &out, &[]);
    assert!(stderr.contains("link"), "{stderr}");
    assert_eq!(
        fs::read(world.out("outside/a.html")).expect("outside"),
        b"theirs"
    );
    // the same for a folder that the manifest does not name: nothing is written through it
    write(&out.join("sheet.json"), listing("index.html").as_bytes());
    let (code, stdout, stderr) = world.sheet(&["-f"], &out, &[]);
    assert_ne!(code, 0, "{stdout}{stderr}");
    assert_eq!(files(&world.out("outside")).len(), 1);
}

#[test]
fn a_manifest_that_is_no_file_of_a_sheet_is_refused() {
    let world = World::new();
    let out = world.out("sheet");
    write(&out.join("sheet.json"), b"{\"files\": 1}");
    world.refused(&["-f"], &out, &[]);
    // larger than any sheet
    fs::File::create(out.join("sheet.json"))
        .and_then(|file| file.set_len(65 * 1024 * 1024))
        .expect("large file");
    let (code, _, stderr) = world.sheet(&["-f"], &out, &[]);
    assert_ne!(code, 0);
    assert!(stderr.contains("too large"), "{stderr}");
    // a link
    fs::remove_file(out.join("sheet.json")).expect("remove");
    write(&world.out("other.json"), b"{\"files\": {}}");
    symlink(world.out("other.json"), out.join("sheet.json")).expect("link");
    world.refused(&["-f"], &out, &[]);
}

#[test]
fn an_install_without_textures_still_gives_a_sheet() {
    let world = World::with_texture("dz\\gone\\wall_co.paa");
    let out = world.out("sheet");
    let (code, stdout, stderr) = world.sheet(&[], &out, &[]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stderr.contains("render-missing-texture"), "{stderr}");
    let manifest = manifest(&out);
    assert_eq!(pages_of(&manifest), ["a", "b"]);
    assert!(count(&manifest, "img/") >= 6);
}

#[test]
fn no_generated_file_has_a_local_path() {
    let world = World::with_texture("dz\\gone\\wall_co.paa");
    let mod_folder = world.tmp.path().join("@Extra");
    write(
        &mod_folder.join("addons/m.pbo"),
        &support::raw_pbo(
            &[("c.p3d", &model(0.75, "")), ("bad.p3d", b"ODOL")],
            &[("prefix", "extra\\x")],
        ),
    );
    let out = world.out("sheet");
    let mods = mod_folder.to_str().expect("utf-8");
    world.made(&["--all", "-m", mods], &out, &[]);
    let user = std::env::var("USER").unwrap_or_default();
    let mut local = vec![
        world.tmp.path().to_str().expect("utf-8").to_string(),
        "zq7user".to_string(),
        std::env::var("HOME").expect("HOME"),
    ];
    // short and common names are also words of a page
    if user.len() >= 4 && !["root", "user", "runner", "build"].contains(&user.as_str()) {
        local.push(user);
    }
    for (path, bytes) in files(&out) {
        for part in &local {
            let found = bytes.windows(part.len()).any(|w| w == part.as_bytes());
            assert!(!found, "{path} has {part}");
        }
    }
}

#[test]
fn two_runs_give_the_same_files() {
    let world = World::new();
    let (first, second) = (world.out("first"), world.out("second"));
    world.made(&["--threads", "1"], &first, &[]);
    fs::remove_dir_all(&world.cache).expect("no cache");
    world.made(&["--threads", "4"], &second, &[]);
    assert_eq!(files(&first), files(&second));
}

#[test]
fn the_pictures_are_kept_and_refresh_draws_them_again() {
    let world = World::new();
    let out = world.out("sheet");
    world.made(&[], &out, &[]);
    let lists = world.lists();
    assert_eq!(lists.len(), 2);
    world.made(&["-f"], &out, &[]);
    assert_eq!(world.lists(), lists);
    world.made(&["-f", "--refresh"], &out, &[]);
    let drawn = world.lists();
    assert!(lists.iter().all(|(path, inode)| drawn[path] != *inode));
}
