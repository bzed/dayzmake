//! `dayzmake model serve`: the loop that keeps a catalogue current, driven by calls.
//!
//! A test that drives the loop runs in a process of its own, which has its environment: `HOME`, the `XDG_*`
//! variables and the cache are below a temporary folder.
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

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use dayzmake::api::ApiContext;
use dayzmake::api::steam::Branch;
use dayzmake::commands::model_serve::{Action, ServeArgs, Serving, Settings, Watch};
use dayzmake::commands::model_sheet::{SheetArgs, cmd_sheet};
use dayzmake_core::index::cache::InputStamp;
use dayzmake_core::p3d::P3D;
use dayzmake_core::warning::Warnings;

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
};
"#;

/// The variable that says which test this process runs in its own environment.
const CHILD: &str = "DAYZMAKE_SERVE_TEST";
/// A wait that only a hang reaches.
const HANG: Duration = Duration::from_mins(2);

/// The synthetic house, stretched by `scale`, whose visual LOD has `texture`.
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

/// The structures of the game at `game`: `Addons/structures.pbo` has `model(scale, texture)` at each path.
fn structures(game: &Path, models: &[(&str, f32)], texture: &str) {
    let bytes: Vec<(&str, Vec<u8>)> = models
        .iter()
        .map(|(name, scale)| (*name, model(*scale, texture)))
        .collect();
    let entries: Vec<(&str, &[u8])> = bytes.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    write(
        &game.join("Addons/structures.pbo"),
        &support::raw_pbo(&entries, &[("prefix", "dz\\structures\\res")]),
    );
}

struct World {
    root: PathBuf,
    game: PathBuf,
    cache: PathBuf,
}

impl World {
    fn new(root: &Path) -> World {
        let world = World {
            root: root.to_path_buf(),
            game: root.join("game"),
            cache: root.join("cache"),
        };
        fs::create_dir_all(root.join("home")).expect("home");
        write(
            &world.game.join("dta/scripts.pbo"),
            &support::raw_pbo(&[("3_Game/a.c", b"class A {}\n")], &[("prefix", "scripts")]),
        );
        write(
            &world.game.join("Addons/config.pbo"),
            &support::raw_pbo(
                &[("config.cpp", CONFIG.as_bytes())],
                &[("prefix", "dz\\config")],
            ),
        );
        world.structures(&[("a.p3d", 1.0), ("b.p3d", 1.25)]);
        world
    }

    fn structures(&self, models: &[(&str, f32)]) {
        self.structures_with(models, "");
    }

    fn structures_with(&self, models: &[(&str, f32)], texture: &str) {
        structures(&self.game, models, texture);
    }

    /// The command with the environment of this world.
    fn command(&self, program: &Path) -> Command {
        let home = self.root.join("home");
        let mut command = Command::new(program);
        command
            .env("STEAM_ROOT", self.root.join("nosteam"))
            .env("DAYZMAKE_CACHE", &self.cache)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_DATA_HOME", home.join("data"))
            .current_dir(&home);
        command
    }

    fn serve_command(&self, args: &[&str]) -> Command {
        let mut command = self.command(Path::new(env!("CARGO_BIN_EXE_dayzmake")));
        command
            .args(["model", "serve", "--dayz"])
            .arg(&self.game)
            .args(args)
            .stdin(Stdio::null());
        command
    }

    fn context(&self) -> ApiContext {
        ApiContext {
            branch: Branch::Stable,
            dayz: Some(self.game.clone()),
            mods: String::new(),
            refresh: false,
        }
    }

    /// The folders of the catalogues in the cache.
    fn catalogues(&self) -> Vec<PathBuf> {
        folders(&self.cache.join("sheet"))
    }
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries.map(|e| e.expect("entry").path()).collect();
    found.retain(|path| path.is_dir());
    found.sort();
    found
}

/// The world of the test `name`, in the process that has its environment. Else it runs this process and gives
/// nothing.
fn isolated(name: &str) -> Option<World> {
    if let Some(root) = std::env::var_os(CHILD) {
        return Some(World {
            root: PathBuf::from(&root),
            game: PathBuf::from(&root).join("game"),
            cache: PathBuf::from(&root).join("cache"),
        });
    }
    let tmp = tempfile::tempdir().expect("tmp");
    let world = World::new(tmp.path());
    let program = std::env::current_exe().expect("the test program");
    let output = world
        .command(&program)
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(CHILD, tmp.path())
        .output()
        .expect("run");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    None
}

/// The loop with its lines and warnings.
struct Run {
    serving: Serving,
    lines: Vec<String>,
    warnings: Warnings,
}

impl Run {
    fn open(world: &World, names: &[String], settings: Settings) -> Run {
        Self::open_with(world.context(), names, settings)
    }

    fn open_with(context: ApiContext, names: &[String], settings: Settings) -> Run {
        let mut args = ServeArgs::default();
        args.listen = Some("127.0.0.1:0");
        args.names = names;
        let mut lines = Vec::new();
        let mut warnings = Warnings::new();
        let serving = Serving::open(
            context,
            args,
            settings,
            &mut |line| lines.push(line),
            &mut warnings,
        )
        .expect("open");
        Run {
            serving,
            lines,
            warnings,
        }
    }

    fn update(&mut self) {
        let lines = &mut self.lines;
        self.serving
            .update(&mut |line| lines.push(line), &mut self.warnings)
            .expect("update");
    }

    fn check(&mut self) {
        let lines = &mut self.lines;
        self.serving
            .check(&mut |line| lines.push(line), &mut self.warnings);
    }

    /// The lines since the last call.
    fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    fn get(&self, path: &str) -> (u16, Vec<u8>) {
        get(self.serving.address(), path)
    }

    fn page(&self, path: &str) -> String {
        let (status, body) = self.get(path);
        assert_eq!(status, 200, "{path}");
        String::from_utf8(body).expect("text")
    }

    fn notes(&self) -> String {
        let lines: Vec<String> = self
            .warnings
            .warnings()
            .iter()
            .map(ToString::to_string)
            .collect();
        lines.join("\n")
    }

    /// Drops the warnings and notes that are kept so far.
    fn forget_notes(&mut self) {
        self.warnings = Warnings::new();
    }
}

fn get(address: SocketAddr, path: &str) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(address).expect("connect");
    stream.set_read_timeout(Some(HANG)).expect("timeout");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
    )
    .expect("request");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("answer");
    let end = answer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("head");
    let status = String::from_utf8_lossy(&answer[9..12])
        .parse()
        .expect("status");
    (status, answer[end + 4..].to_vec())
}

fn stamp(size: u64) -> Vec<InputStamp> {
    vec![InputStamp::new(PathBuf::from("a.pbo"), size, 1)]
}

#[test]
fn watch_waits_until_the_files_are_still() {
    let mut watch = Watch::default();
    assert_eq!(watch.observe(Some(stamp(1))), Action::Wait);
    assert_eq!(watch.observe(Some(stamp(1))), Action::Generate);
    watch.built(stamp(1));
    assert_eq!(watch.observe(Some(stamp(1))), Action::Nothing);
    assert_eq!(watch.observe(Some(stamp(2))), Action::Wait);
    assert_eq!(watch.observe(Some(stamp(3))), Action::Wait);
    assert_eq!(watch.observe(Some(stamp(3))), Action::Generate);
    // back to the built files before the run: nothing to do
    assert_eq!(watch.observe(Some(stamp(1))), Action::Nothing);
    assert_eq!(watch.observe(Some(stamp(3))), Action::Wait);
}

#[test]
fn watch_ignores_a_game_that_is_not_there() {
    let mut watch = Watch::default();
    watch.built(stamp(1));
    assert_eq!(watch.observe(None), Action::Wait);
    assert_eq!(watch.observe(None), Action::Wait);
    assert_eq!(watch.observe(Some(stamp(2))), Action::Wait);
    assert_eq!(watch.observe(None), Action::Wait);
    // the count starts again after the game was gone
    assert_eq!(watch.observe(Some(stamp(2))), Action::Wait);
    assert_eq!(watch.observe(Some(stamp(2))), Action::Generate);
}

#[test]
fn a_used_port_is_an_error_before_any_work() {
    let tmp = tempfile::tempdir().expect("tmp");
    let world = World::new(tmp.path());
    let used = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = used.local_addr().expect("address").to_string();
    let output = world
        .serve_command(&["--listen", &address])
        .output()
        .expect("run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(&address), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(!world.cache.exists(), "nothing was read");
}

#[test]
fn a_short_interval_is_an_error() {
    let tmp = tempfile::tempdir().expect("tmp");
    let world = World::new(tmp.path());
    for interval in ["4", "0", "x", "-5"] {
        let output = world
            .serve_command(&["--listen", "127.0.0.1:0", "--interval", interval])
            .output()
            .expect("run");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains("--interval"), "{stderr}");
    }
    let output = world
        .serve_command(&["--listen", "localhost:8765"])
        .output()
        .expect("run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("--listen"), "{stderr}");
}

#[test]
fn an_address_that_is_not_loopback_gives_a_note() {
    let Some(world) = isolated("an_address_that_is_not_loopback_gives_a_note") else {
        return;
    };
    for (listen, visible) in [
        ("0.0.0.0:0", true),
        ("[::]:0", true),
        ("127.0.0.2:0", false),
        ("[::1]:0", false),
        ("[::ffff:127.0.0.1]:0", false),
    ] {
        let mut args = ServeArgs::default();
        args.listen = Some(listen);
        let mut warnings = Warnings::new();
        let serving = Serving::open(
            world.context(),
            args,
            Settings::default(),
            &mut |_| {},
            &mut warnings,
        );
        // a machine without IPv6 cannot listen on these
        if serving.is_err() && listen.starts_with('[') {
            continue;
        }
        drop(serving.expect("open"));
        let notes: Vec<String> = warnings
            .warnings()
            .iter()
            .map(ToString::to_string)
            .collect();
        let notes = notes.join("\n");
        assert_eq!(notes.contains("visible"), visible, "{listen}: {notes}");
    }
}

#[test]
fn verbose_says_what_was_read_on_stderr() {
    let tmp = tempfile::tempdir().expect("tmp");
    let world = World::new(tmp.path());
    let mut child = world
        .serve_command(&["-v", "--listen", "127.0.0.1:0"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run");
    let stderr = child.stderr.take().expect("stderr");
    let served = Served::new(child, stderr);
    let line = served.line();
    assert!(line.starts_with("# config vanilla: "), "{line}");
}

#[test]
fn the_first_version_comes_before_the_pictures() {
    let Some(world) = isolated("the_first_version_comes_before_the_pictures") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    let address = run.serving.address();
    assert_eq!(run.take(), [format!("Serving http://{address}/")]);
    assert_eq!(run.get("/").0, 404);
    run.update();
    assert_eq!(
        run.take(),
        [
            "Version 1: 2 models, 0 of 12 pictures",
            "Version 2: 2 models, 12 of 12 pictures",
        ]
    );
    let index = run.page("/");
    assert!(index.contains("Building models"), "{index}");
    assert!(!index.contains("Not drawn yet"), "{index}");
    let first = world.catalogues()[0].join("versions/1/index.html");
    let first = fs::read_to_string(first).expect("the last version stays");
    assert!(first.contains("Not drawn yet"), "{first}");
    assert!(!first.contains("see the problems"), "{first}");

    // a second update draws nothing and gives one version
    run.update();
    assert_eq!(run.take(), ["Version 3: 2 models, 12 of 12 pictures"]);
}

#[test]
fn each_storey_of_a_model_has_a_plan_on_its_page() {
    let Some(world) = isolated("each_storey_of_a_model_has_a_plan_on_its_page") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.take();
    run.update();
    let index = run.page("/");
    // the page of the first model of the side list
    let page = index
        .split("href=\"")
        .find_map(|rest| rest.strip_prefix("m/"))
        .and_then(|rest| rest.split('"').next())
        .expect("a link to the page of a model");
    let page = run.page(&format!("/m/{page}"));
    assert!(
        page.contains("<h3>Storey 1: the walls cut at 1.30&#160;m</h3>"),
        "{page}"
    );
    assert!(
        page.contains("<h3>Storey 2: the walls cut at 3.70&#160;m</h3>"),
        "{page}"
    );
    // the plan of each storey is served
    let plans: Vec<&str> = page
        .split("../plan/")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(plans.len(), 4, "two plans, each with an image and a link");
    let mut served: Vec<&str> = plans.clone();
    served.dedup();
    for plan in served {
        let (status, body) = run.get(&format!("/plan/{plan}"));
        assert_eq!(status, 200, "{plan}");
        assert!(body.starts_with(b"<svg "), "{plan}");
    }
}

#[test]
fn a_version_comes_at_most_once_each_interval_while_it_draws() {
    let Some(world) = isolated("a_version_comes_at_most_once_each_interval_while_it_draws") else {
        return;
    };
    let settings = Settings::default().with_publish_every(Duration::ZERO);
    let mut run = Run::open(&world, &[], settings);
    run.take();
    run.update();
    assert_eq!(
        run.take(),
        [
            "Version 1: 2 models, 0 of 12 pictures",
            "Version 2: 2 models, 6 of 12 pictures",
            "Version 3: 2 models, 12 of 12 pictures",
        ]
    );
}

#[test]
fn a_changed_pbo_gives_a_new_version() {
    let Some(world) = isolated("a_changed_pbo_gives_a_new_version") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    run.take();
    run.check();
    assert_eq!(run.take(), Vec::<String>::new());

    let index = run.page("/");
    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.25)]);
    run.check();
    assert_eq!(
        run.take(),
        Vec::<String>::new(),
        "the files can still change"
    );
    run.check();
    assert_eq!(
        run.take(),
        [
            "Version 3: 2 models, 0 of 12 pictures",
            "Version 4: 2 models, 12 of 12 pictures",
        ]
    );
    assert_ne!(run.page("/"), index);
    run.check();
    assert_eq!(run.take(), Vec::<String>::new());
}

#[test]
fn a_version_is_not_written_into_a_folder_that_is_served() {
    let Some(world) = isolated("a_version_is_not_written_into_a_folder_that_is_served") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let versions = world.catalogues()[0].join("versions");
    let served = tree(&versions.join("2"));
    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.25)]);
    // one version: the served one and the one before it stay
    run.update();
    assert_eq!(
        run.take().last().map(String::as_str),
        Some("Version 4: 2 models, 12 of 12 pictures")
    );
    assert_eq!(
        folders(&versions),
        [versions.join("2"), versions.join("3"), versions.join("4")]
    );
    let served_now = tree(&versions.join("4"));
    run.update();
    assert_eq!(
        tree(&versions.join("4")),
        served_now,
        "the last version does not change"
    );
    assert_ne!(
        served[&versions.join("2/index.html")],
        served_now[&versions.join("4/index.html")]
    );
}

fn tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut found = std::collections::BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).expect("read_dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.insert(path.clone(), fs::read(&path).expect("read"));
            }
        }
    }
    found
}

#[test]
fn a_failed_run_keeps_the_last_version() {
    let Some(world) = isolated("a_failed_run_keeps_the_last_version") else {
        return;
    };
    let names = ["res\\\\a".to_string()];
    let mut run = Run::open(&world, &names, Settings::default());
    run.update();
    run.take();
    let index = run.page("/");

    world.structures(&[("b.p3d", 1.25)]);
    run.check();
    run.check();
    run.check();
    assert_eq!(run.take(), Vec::<String>::new());
    assert_eq!(run.page("/"), index);
    let notes = run.notes();
    assert_eq!(
        notes.matches("the last version stays").count(),
        1,
        "{notes}"
    );

    // the game is gone for a while
    let gone = world.root.join("gone");
    fs::rename(&world.game, &gone).expect("away");
    run.check();
    assert_eq!(run.page("/"), index);
    fs::rename(&gone, &world.game).expect("back");

    world.structures(&[("a.p3d", 1.0), ("b.p3d", 1.25)]);
    run.check();
    run.check();
    assert!(!run.take().is_empty(), "{}", run.notes());
}

#[test]
fn a_version_of_mixed_files_is_not_published() {
    let Some(world) = isolated("a_version_of_mixed_files_is_not_published") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.take();
    let mut lines = Vec::new();
    run.serving
        .update(
            &mut |line| {
                // after the first version, before the pictures
                world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.25)]);
                lines.push(line);
            },
            &mut run.warnings,
        )
        .expect("update");
    assert_eq!(lines, ["Version 1: 2 models, 0 of 12 pictures"]);
    assert!(
        run.notes().contains("changed during the run"),
        "{}",
        run.notes()
    );
    run.check();
    run.check();
    assert_eq!(
        run.take().last().map(String::as_str),
        Some("Version 3: 2 models, 12 of 12 pictures")
    );
}

#[test]
fn the_last_version_stays_served() {
    let Some(world) = isolated("the_last_version_stays_served") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let index = run.page("/");
    drop(run);

    // the next start serves it before it reads the game
    let mut run = Run::open(&world, &[], Settings::default());
    assert_eq!(run.page("/"), index);
    run.take();
    run.update();
    assert_eq!(run.take(), ["Version 3: 2 models, 12 of 12 pictures"]);
}

#[test]
fn files_of_no_version_are_deleted() {
    let Some(world) = isolated("files_of_no_version_are_deleted") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let folder = world.catalogues()[0].clone();
    drop(run);
    let stray = folder.join(format!("{}.webp", "0".repeat(40)));
    write(&stray, b"old");
    let old = SystemTime::now() - Duration::from_hours(2);
    fs::File::options()
        .write(true)
        .open(&stray)
        .and_then(|file| file.set_modified(old))
        .expect("time");
    write(
        &folder.join("versions/99/half"),
        b"of a run that was stopped",
    );

    run = Run::open(&world, &[], Settings::default());
    assert!(!folder.join("versions/99").exists());
    run.update();
    assert!(!stray.exists());
    let versions: Vec<String> = folders(&folder.join("versions"))
        .iter()
        .map(|path| {
            path.file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(versions, ["2", "3"]);
    assert_eq!(run.get("/").0, 200);
}

#[test]
fn a_second_serve_of_the_same_catalogue_is_an_error() {
    let Some(world) = isolated("a_second_serve_of_the_same_catalogue_is_an_error") else {
        return;
    };
    let run = Run::open(&world, &[], Settings::default());
    let mut args = ServeArgs::default();
    args.listen = Some("127.0.0.1:0");
    let second = Serving::open(
        world.context(),
        args,
        Settings::default(),
        &mut |_| {},
        &mut Warnings::new(),
    );
    let error = second.err().expect("an error").to_string();
    assert!(error.contains("already"), "{error}");
    drop(run);
    drop(Run::open(&world, &[], Settings::default()));
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the type of the function that gives the free space"
)]
fn little(_: &Path) -> std::io::Result<u64> {
    Ok(500_000_000)
}

#[test]
fn too_little_disk_is_an_error_that_names_both_sizes() {
    let Some(world) = isolated("too_little_disk_is_an_error_that_names_both_sizes") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default().with_free_space(little));
    run.take();
    let error = run
        .serving
        .update(&mut |line| panic!("{line}"), &mut run.warnings)
        .expect_err("too little");
    let error = error.to_string();
    assert!(error.contains("500 MB"), "{error}");
    assert!(error.contains("900 kB"), "{error}");
    assert!(error.contains("1.0 GB"), "{error}");
}

const MINUTE: Duration = Duration::from_mins(1);

/// The paths of the URLs of the pictures of the version in `folder`.
fn pictures_of(folder: &Path) -> Vec<String> {
    tree(&folder.join("img"))
        .keys()
        .map(|path| format!("/img/{}", path.file_name().expect("name").to_string_lossy()))
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    folders(dir)
        .iter()
        .map(|path| {
            path.file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[test]
fn an_open_page_keeps_its_pictures() {
    let Some(world) = isolated("an_open_page_keeps_its_pictures") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let versions = world.catalogues()[0].join("versions");
    let open = pictures_of(&versions.join("2"));
    assert_ne!(open.len(), 0);
    let found = |run: &Run| open.iter().filter(|p| run.get(p).0 == 200).count();

    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.75)]);
    run.check();
    run.check();
    assert_eq!(found(&run), open.len(), "after the last version of a run");
    run.serving.expire(Instant::now() + MINUTE * 9);
    assert_eq!(found(&run), open.len(), "before its time");
    run.serving.expire(Instant::now() + MINUTE * 11);
    assert!(found(&run) < open.len(), "after its time");
    assert_eq!(names(&versions), ["3", "4"]);
    assert_eq!(run.get("/").0, 200);
}

#[test]
fn a_second_complete_version_replaces_the_oldest() {
    let Some(world) = isolated("a_second_complete_version_replaces_the_oldest") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let versions = world.catalogues()[0].join("versions");
    for scale in [1.5, 2.0] {
        world.structures(&[("a.p3d", scale), ("b.p3d", 1.25)]);
        run.check();
        run.check();
    }
    assert_eq!(names(&versions), ["4", "5", "6"]);
    let before = pictures_of(&versions.join("4"));
    assert!(before.iter().all(|p| run.get(p).0 == 200));

    // the complete versions are known after a start
    drop(run);
    let run = Run::open(&world, &[], Settings::default());
    assert_eq!(names(&versions), ["4", "5", "6"]);
    assert!(before.iter().all(|p| run.get(p).0 == 200));
}

#[test]
fn a_download_runs_through_the_swaps() {
    const SIZE: usize = 32 * 1024 * 1024;
    let Some(world) = isolated("a_download_runs_through_the_swaps") else {
        return;
    };
    drop(Run::open(&world, &[], Settings::default()));
    // a version of an earlier process with a file that no buffer of a socket holds
    let version = world.catalogues()[0].join("versions/1");
    let name = format!("img/{}.webp", "1".repeat(40));
    write(&version.join(&name), &vec![7; SIZE]);
    let manifest = format!(
        r#"{{"files":{{"{name}":{{"size":{SIZE},"sha1":"{}","content_type":"image/webp"}}}}}}"#,
        "1".repeat(40)
    );
    write(&version.join("sheet.json"), manifest.as_bytes());
    write(&version.join("complete"), b"");

    let settings = Settings::default().with_keep_complete(Duration::ZERO);
    let mut run = Run::open(&world, &[], settings);
    let mut download = TcpStream::connect(run.serving.address()).expect("connect");
    download.set_read_timeout(Some(HANG)).expect("timeout");
    write!(
        download,
        "GET /{name} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
    )
    .expect("request");
    let mut start = [0; 12];
    download.read_exact(&mut start).expect("start");
    run.update();
    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.25)]);
    run.update();
    assert!(!version.exists());
    assert_eq!(run.get(&format!("/{name}")).0, 404);
    let mut rest = Vec::new();
    download.read_to_end(&mut rest).expect("rest");
    let body = rest.len().checked_sub(SIZE).expect("the whole file");
    assert_eq!(rest[body..], vec![7; SIZE]);
}

fn set_mode(folder: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).expect("chmod");
}

#[test]
fn a_run_that_fails_while_drawing_keeps_the_complete_version() {
    let Some(world) = isolated("a_run_that_fails_while_drawing_keeps_the_complete_version") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    run.take();
    let folder = world.catalogues()[0].clone();
    let complete = pictures_of(&folder.join("versions/2"));
    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.75)]);
    // No picture can be stored: a folder is in the place of the list of each model. File modes would not do, because
    // the tests also run as root.
    let lists: Vec<PathBuf> = fs::read_dir(&folder)
        .expect("folder")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    assert_eq!(lists.len(), 2);
    for list in &lists {
        fs::remove_file(list).expect("remove");
        fs::create_dir(list).expect("folder");
    }
    for _ in 0..6 {
        run.check();
    }
    for list in &lists {
        fs::remove_dir(list).expect("remove");
    }
    assert_eq!(run.take(), ["Version 3: 2 models, 0 of 12 pictures"]);
    assert_eq!(names(&folder.join("versions")), ["2", "3"]);
    assert!(complete.iter().all(|p| run.get(p).0 == 200));
    let notes = run.notes();
    assert_eq!(
        notes.matches("the last version stays").count(),
        1,
        "{notes}"
    );
    run.check();
    assert_eq!(run.take(), ["Version 4: 2 models, 12 of 12 pictures"]);
}

/// The free bytes that [`free`] gives, in the process of one test.
static FREE: AtomicU64 = AtomicU64::new(1 << 50);

#[expect(
    clippy::unnecessary_wraps,
    reason = "the type of the function that gives the free space"
)]
fn free(_: &Path) -> std::io::Result<u64> {
    Ok(FREE.load(Ordering::Relaxed))
}

/// The reads of the free space until one says that the disk is full; 0 for never.
static FULL_AT: AtomicU64 = AtomicU64::new(0);

#[expect(
    clippy::unnecessary_wraps,
    reason = "the type of the function that gives the free space"
)]
fn full_once(_: &Path) -> std::io::Result<u64> {
    let left = FULL_AT.load(Ordering::Relaxed);
    FULL_AT.store(left.saturating_sub(1), Ordering::Relaxed);
    Ok(if left == 1 { 500_000_000 } else { 1 << 50 })
}

#[test]
fn the_disk_is_checked_while_the_pictures_are_drawn() {
    let Some(world) = isolated("the_disk_is_checked_while_the_pictures_are_drawn") else {
        return;
    };
    let settings = Settings::default()
        .with_free_space(full_once)
        .with_disk_check_every(1);
    let mut run = Run::open(&world, &[], settings);
    run.take();
    let lines = &mut run.lines;
    let error = run
        .serving
        .update(
            &mut |line| {
                // the second look at the disk after the first version is that of the second model that is
                // drawn; the version after the drawing would be the third
                FULL_AT.store(2, Ordering::Relaxed);
                lines.push(line);
            },
            &mut run.warnings,
        )
        .expect_err("full");
    assert!(error.to_string().contains("not enough disk"), "{error}");
    assert_eq!(run.take(), ["Version 1: 2 models, 0 of 12 pictures"]);
}

#[test]
fn a_full_disk_is_said_once() {
    let Some(world) = isolated("a_full_disk_is_said_once") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default().with_free_space(free));
    run.update();
    run.take();
    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.75)]);
    FREE.store(900_000_000, Ordering::Relaxed);
    run.check();
    run.check();
    let after_one = run.warnings.warnings().len();
    for less in 1..5 {
        FREE.store(900_000_000 - less * 7_000_000, Ordering::Relaxed);
        run.check();
    }
    assert_eq!(run.warnings.warnings().len(), after_one, "{}", run.notes());
    assert_eq!(run.take(), Vec::<String>::new());
}

#[test]
fn a_second_outage_is_said_again() {
    let Some(world) = isolated("a_second_outage_is_said_again") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let gone = world.root.join("gone");
    for outage in 1..=2 {
        fs::rename(&world.game, &gone).expect("away");
        run.check();
        run.check();
        fs::rename(&gone, &world.game).expect("back");
        run.check();
        let notes = run.notes();
        assert_eq!(
            notes.matches("the last version stays").count(),
            outage,
            "{notes}"
        );
    }
}

#[test]
fn a_warning_is_not_said_for_each_version() {
    let Some(world) = isolated("a_warning_is_not_said_for_each_version") else {
        return;
    };
    world.structures_with(&[("a.p3d", 1.0)], "dz\\gone\\wall_co.paa");
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let count = |run: &Run| run.notes().matches("render-missing-texture").count();
    assert_eq!(count(&run), 1, "{}", run.notes());
    run.update();
    assert_eq!(count(&run), 1, "{}", run.notes());
}

/// A Steam library with the workshop folder of an alias mod that cannot be read.
fn broken_alias(world: &World) {
    let apps = world.root.join("nosteam/steamapps");
    write(&apps.join("appmanifest_221100.acf"), b"\"AppState\" {}\n");
    let folder = apps.join("workshop/content/221100/1559212036");
    fs::create_dir_all(folder.parent().expect("parent")).expect("workshop");
    // a link to itself: not even root can read it
    std::os::unix::fs::symlink(&folder, &folder).expect("link");
}

#[test]
fn a_skipped_mod_is_said_once() {
    let Some(world) = isolated("a_skipped_mod_is_said_once") else {
        return;
    };
    broken_alias(&world);
    let mut context = world.context();
    context.mods = "aliases".to_string();
    let mut args = ServeArgs::default();
    args.listen = Some("127.0.0.1:0");
    let mut warnings = Warnings::new();
    let mut serving = Serving::open(
        context,
        args,
        Settings::default(),
        &mut |_| {},
        &mut warnings,
    )
    .expect("open");
    serving.update(&mut |_| {}, &mut warnings).expect("update");
    let notes: Vec<String> = warnings
        .warnings()
        .iter()
        .map(ToString::to_string)
        .collect();
    let notes = notes.join("\n");
    assert_eq!(notes.matches("skipping mod cf").count(), 1, "{notes}");
}

/// The game is in a Steam library, is served, and moves to another library. With `leave_folder`, the empty
/// folder of the game stays where it was, as Steam can leave it. The move counts at the second check.
fn serve_a_game_that_moves(world: &World, leave_folder: bool) {
    let steam = world.root.join("nosteam");
    let second = world.root.join("library");
    let manifest = b"\"AppState\"\n{\n\t\"installdir\"\t\"DayZ\"\n\t\"buildid\"\t\"1\"\n}\n";
    write(
        &steam.join("steamapps/libraryfolders.vdf"),
        format!("\"path\"\t\"{}\"\n", second.display()).as_bytes(),
    );
    write(&steam.join("steamapps/appmanifest_221100.acf"), manifest);
    fs::create_dir_all(steam.join("steamapps/common")).expect("common");
    fs::create_dir_all(second.join("steamapps/common")).expect("common");
    fs::rename(&world.game, steam.join("steamapps/common/DayZ")).expect("install");

    let mut context = world.context();
    context.dayz = None;
    let mut args = ServeArgs::default();
    args.listen = Some("127.0.0.1:0");
    let mut warnings = Warnings::new();
    let mut lines = Vec::new();
    let mut serving = Serving::open(
        context,
        args,
        Settings::default(),
        &mut |_| {},
        &mut warnings,
    )
    .expect("open");
    serving
        .update(&mut |line| lines.push(line), &mut warnings)
        .expect("update");
    lines.clear();

    fs::rename(
        steam.join("steamapps/common/DayZ"),
        second.join("steamapps/common/DayZ"),
    )
    .expect("move");
    fs::rename(
        steam.join("steamapps/appmanifest_221100.acf"),
        second.join("steamapps/appmanifest_221100.acf"),
    )
    .expect("manifest");
    if leave_folder {
        fs::create_dir(steam.join("steamapps/common/DayZ")).expect("old folder");
    }
    serving.check(&mut |line| lines.push(line), &mut warnings);
    assert!(
        lines.is_empty(),
        "the first check waits: {:?}",
        warnings.warnings()
    );
    serving.check(&mut |line| lines.push(line), &mut warnings);
    assert!(!lines.is_empty(), "{:?}", warnings.warnings());
}

#[test]
fn a_game_that_moves_is_found_again() {
    let Some(world) = isolated("a_game_that_moves_is_found_again") else {
        return;
    };
    serve_a_game_that_moves(&world, false);
}

#[test]
fn a_game_that_moves_and_leaves_its_folder_is_found_again() {
    let Some(world) = isolated("a_game_that_moves_and_leaves_its_folder_is_found_again") else {
        return;
    };
    serve_a_game_that_moves(&world, true);
}

/// The game moves to the second library and its old folder keeps all its files: the second check makes the
/// catalogue again, and its new version reads the model of the new folder.
#[test]
fn a_game_that_moves_with_old_files_intact_is_found_after_two_checks() {
    let Some(world) = isolated("a_game_that_moves_with_old_files_intact_is_found_after_two_checks")
    else {
        return;
    };
    let steam = Steam::new(&world);
    steam.install(&world);
    let mut run = Run::open_with(steam_context(&world), &[], Settings::default());
    run.update();
    run.take();
    let folder = one_catalogue(&world);
    let pages = newest_pages(&folder);

    // the game is copied to the second library; the old folder keeps all its files
    copy_tree(
        &steam.first.join("steamapps/common/DayZ"),
        &steam.second.join("steamapps/common/DayZ"),
    );
    fs::rename(
        steam.first.join("steamapps/appmanifest_221100.acf"),
        steam.second.join("steamapps/appmanifest_221100.acf"),
    )
    .expect("manifest");
    // the model of the new folder is not the model of the old folder
    structures(
        &steam.second.join("steamapps/common/DayZ"),
        &[("a.p3d", 2.0), ("b.p3d", 2.5)],
        "",
    );

    run.check();
    assert!(
        run.take().is_empty(),
        "the first check waits: {}",
        run.notes()
    );
    run.check();
    let lines = versions(&run.take());
    assert!(!lines.is_empty(), "{}", run.notes());
    assert!(
        lines
            .last()
            .expect("a version")
            .ends_with("12 of 12 pictures"),
        "{lines:?}\n{}",
        run.notes()
    );
    assert_ne!(newest_pages(&folder), pages, "the model of the new folder");
    run.check();
    assert!(run.take().is_empty(), "{}", run.notes());
}

/// The pages of the newest version of the catalogue `folder`, in the order of their names.
fn newest_pages(folder: &Path) -> Vec<Vec<u8>> {
    let newest = folders(&folder.join("versions"))
        .into_iter()
        .filter_map(|path| {
            let number = path.file_name()?.to_str()?.parse::<u64>().ok()?;
            Some((number, path))
        })
        .max_by_key(|(number, _)| *number);
    let Some((_, dir)) = newest else {
        return Vec::new();
    };
    tree(&dir).into_values().collect()
}

/// The manifest of the game, as Steam writes it.
const MANIFEST: &[u8] = b"\"AppState\"\n{\n\t\"installdir\"\t\"DayZ\"\n\t\"buildid\"\t\"1\"\n}\n";

/// A fake Steam. `first` is `root/nosteam`, the root of [`World::command`], and `second` is `root/library`, which
/// the `libraryfolders.vdf` of the first names. Both have the manifest of the game.
struct Steam {
    first: PathBuf,
    second: PathBuf,
}

impl Steam {
    fn new(world: &World) -> Steam {
        let first = world.root.join("nosteam");
        let second = world.root.join("library");
        for library in [&first, &second] {
            write(&library.join("steamapps/appmanifest_221100.acf"), MANIFEST);
            fs::create_dir_all(library.join("steamapps/common")).expect("common");
        }
        write(
            &first.join("steamapps/libraryfolders.vdf"),
            format!("\"path\"\t\"{}\"\n", second.display()).as_bytes(),
        );
        Steam { first, second }
    }

    /// Puts the game of `world` into the first library, as an install of Steam.
    fn install(&self, world: &World) {
        fs::rename(&world.game, self.first.join("steamapps/common/DayZ")).expect("install");
    }

    /// Moves the game and its manifest to the second library, with the times of the files, as Steam does.
    fn move_game(&self) {
        for file in ["steamapps/common/DayZ", "steamapps/appmanifest_221100.acf"] {
            fs::rename(self.first.join(file), self.second.join(file)).expect("move");
        }
    }

    /// The `@cf` workshop mod with the id 1559212036 in the first library: two models at the paths of the game, so
    /// that the mod wins them.
    fn workshop_mod(&self) {
        let addons = self
            .first
            .join("steamapps/workshop/content/221100/1559212036/addons");
        write(
            &addons.join("models.pbo"),
            &support::raw_pbo(
                &[("a.p3d", &model(1.5, "")), ("b.p3d", &model(1.75, ""))],
                &[("prefix", "dz\\structures\\res")],
            ),
        );
    }

    /// Moves the workshop folder with the times of its files to the second library.
    fn move_workshop(&self) {
        fs::rename(
            self.first.join("steamapps/workshop"),
            self.second.join("steamapps/workshop"),
        )
        .expect("workshop");
    }
}

/// A copy of the tree at `from` in `to`.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("mkdir");
    for entry in fs::read_dir(from).expect("read_dir") {
        let path = entry.expect("entry").path();
        let name = path.file_name().expect("name");
        if path.is_dir() {
            copy_tree(&path, &to.join(name));
        } else {
            fs::copy(&path, to.join(name)).expect("copy");
        }
    }
}

/// The context of a world of a Steam install, where `--dayz` says nothing.
fn steam_context(world: &World) -> ApiContext {
    let mut context = world.context();
    context.dayz = None;
    context
}

/// The game moves with its times into the second library of its Steam: the next start finds the stored pictures,
/// in the same folder of the cache.
#[test]
fn a_moved_game_keeps_its_pictures() {
    let Some(world) = isolated("a_moved_game_keeps_its_pictures") else {
        return;
    };
    let steam = Steam::new(&world);
    steam.install(&world);
    let mut run = Run::open_with(steam_context(&world), &[], Settings::default());
    run.update();
    let folder = one_catalogue(&world);
    let pictures = picture_files(&folder);
    assert!(!pictures.is_empty(), "{pictures:?}");
    drop(run);

    // the same command again after the move: a start, not a check
    steam.move_game();
    let mut run = Run::open_with(steam_context(&world), &[], Settings::default());
    run.update();
    let lines = versions(&run.take());
    // one version, and it has all the pictures: the first version of a start after a move
    assert_eq!(lines.len(), 1, "{lines:?}\n{}", run.notes());
    assert!(
        lines[0].ends_with("12 of 12 pictures"),
        "{}\n{}",
        lines[0],
        run.notes()
    );
    assert_eq!(one_catalogue(&world), folder, "the folder of the catalogue");
    assert_eq!(picture_files(&folder), pictures, "the pictures");
}

/// Two installs that `--dayz` gives have two folders of the cache, also when their files are the same.
#[test]
fn two_dayz_folders_have_two_catalogues() {
    let Some(world) = isolated("two_dayz_folders_have_two_catalogues") else {
        return;
    };
    let copy = world.root.join("second-game");
    copy_tree(&world.game, &copy);
    let mut first = Run::open(&world, &[], Settings::default());
    first.update();
    let mut context = world.context();
    context.dayz = Some(copy);
    let mut second = Run::open_with(context, &[], Settings::default());
    second.update();
    assert_eq!(
        world.catalogues().len(),
        2,
        "{:?}",
        names(&world.cache.join("sheet"))
    );
}

/// The stable and the experimental branch of one game have two folders of the cache.
#[test]
fn stable_and_experimental_have_two_catalogues() {
    let Some(world) = isolated("stable_and_experimental_have_two_catalogues") else {
        return;
    };
    let mut stable = Run::open(&world, &[], Settings::default());
    stable.update();
    let mut context = world.context();
    context.branch = Branch::Experimental;
    let mut experimental = Run::open_with(context, &[], Settings::default());
    experimental.update();
    assert_eq!(
        world.catalogues().len(),
        2,
        "{:?}",
        names(&world.cache.join("sheet"))
    );
}

/// A workshop mod that moves to another library has the same catalogue: its workshop id identifies it, not its
/// folder.
#[test]
fn a_workshop_mod_that_moves_keeps_its_catalogue() {
    let Some(world) = isolated("a_workshop_mod_that_moves_keeps_its_catalogue") else {
        return;
    };
    let steam = Steam::new(&world);
    steam.workshop_mod();
    let mut context = world.context();
    context.mods = "cf".to_string();
    let mut run = Run::open_with(context, &[], Settings::default());
    run.update();
    assert!(!run.notes().contains("skipping"), "{}", run.notes());
    let folder = one_catalogue(&world);
    let pictures = picture_files(&folder);
    assert!(!pictures.is_empty(), "{pictures:?}");
    drop(run);

    // the same command again after the move: a start, not a check
    steam.move_workshop();
    let mut context = world.context();
    context.mods = "cf".to_string();
    let mut run = Run::open_with(context, &[], Settings::default());
    run.update();
    let lines = versions(&run.take());
    assert_eq!(lines.len(), 1, "{lines:?}\n{}", run.notes());
    assert!(
        lines[0].ends_with("12 of 12 pictures"),
        "{}\n{}",
        lines[0],
        run.notes()
    );
    assert_eq!(one_catalogue(&world), folder, "the folder of the catalogue");
    assert_eq!(picture_files(&folder), pictures, "the pictures");
}

/// The config of [`workshop_house`]: one building, at its own model.
const EXTRA: &str = r#"
class CfgPatches { class S_Extra { requiredAddons[] = {}; }; };
class CfgVehicles {
    class House { scope = 0; };
    class Land_Extra: House { scope = 2; model = "\dz\structures\res\extra\extra.p3d"; };
};
"#;

/// A workshop mod `id` with a config and a house model at `dz\structures\res\extra\extra.p3d`, in the library
/// `library`. The prefix is not that of the structures of the game: a PBO with the same prefix is not mounted.
fn workshop_house(library: &Path, id: u64) {
    let addons = library.join(format!("steamapps/workshop/content/221100/{id}/addons"));
    write(
        &addons.join("mod.pbo"),
        &support::raw_pbo(
            &[
                ("config.cpp", EXTRA.as_bytes()),
                ("extra.p3d", &model(1.5, "")),
            ],
            &[("prefix", "dz\\structures\\res\\extra")],
        ),
    );
}

/// A mod that is installed after the game only counts at the second check, and its model is in the new version.
#[test]
fn a_new_mod_installed_later_is_found_after_two_checks() {
    let Some(world) = isolated("a_new_mod_installed_later_is_found_after_two_checks") else {
        return;
    };
    let steam = Steam::new(&world);
    steam.install(&world);
    let mut context = steam_context(&world);
    context.mods = "all".to_string();
    let mut run = Run::open_with(context, &[], Settings::default());
    run.update();
    let lines = versions(&run.take());
    assert!(
        lines.last().is_some_and(|line| line.contains("2 models")),
        "{lines:?}\n{}",
        run.notes()
    );

    workshop_house(&steam.first, 999_999);
    run.check();
    assert!(
        run.take().is_empty(),
        "the first check waits: {}",
        run.notes()
    );
    run.check();
    let lines = versions(&run.take());
    assert!(
        lines.last().is_some_and(|line| line.contains("3 models")),
        "{lines:?}\n{}",
        run.notes()
    );
    run.check();
    assert!(run.take().is_empty(), "{}", run.notes());
}

/// An alias that is installed after the game only counts at the second check, and its model is in the new version.
#[test]
fn a_new_alias_installed_later_is_found_after_two_checks() {
    let Some(world) = isolated("a_new_alias_installed_later_is_found_after_two_checks") else {
        return;
    };
    let steam = Steam::new(&world);
    steam.install(&world);
    let mut context = steam_context(&world);
    context.mods = "aliases".to_string();
    let mut run = Run::open_with(context, &[], Settings::default());
    run.update();
    run.take();

    workshop_house(&steam.first, 1_559_212_036);
    run.check();
    assert!(
        run.take().is_empty(),
        "the first check waits: {}",
        run.notes()
    );
    run.check();
    let lines = versions(&run.take());
    assert!(
        lines.last().is_some_and(|line| line.contains("3 models")),
        "{lines:?}\n{}",
        run.notes()
    );
}

/// A workshop mod without a config and without a script takes no part of the catalogue, so the checks find
/// nothing to do.
#[test]
fn serve_all_with_non_config_mod_does_not_rebuild_repeatedly() {
    let Some(world) = isolated("serve_all_with_non_config_mod_does_not_rebuild_repeatedly") else {
        return;
    };
    let steam = Steam::new(&world);
    write(
        &steam
            .first
            .join("steamapps/workshop/content/221100/999999/addons/sounds.pbo"),
        &support::raw_pbo(&[("sound/x.txt", b"x")], &[("prefix", "sound")]),
    );
    let mut context = world.context();
    context.mods = "all".to_string();
    let mut run = Run::open_with(context, &[], Settings::default());
    run.update();
    run.take();
    for _ in 0..3 {
        run.check();
        assert_eq!(run.take(), Vec::<String>::new(), "{}", run.notes());
    }
}

/// The search of the folders at each check finds the same broken mod again: the warning is said once.
#[test]
fn periodic_folder_search_warnings_do_not_repeat() {
    let Some(world) = isolated("periodic_folder_search_warnings_do_not_repeat") else {
        return;
    };
    broken_alias(&world);
    let mut context = world.context();
    context.mods = "aliases".to_string();
    let mut run = Run::open_with(context, &[], Settings::default());
    run.update();
    assert!(run.notes().contains("skipping mod cf"), "{}", run.notes());
    run.forget_notes();
    for _ in 0..3 {
        run.check();
        assert!(!run.notes().contains("api-bad-mod"), "{}", run.notes());
    }
}

/// `model sheet` uses the folder of the pictures that `model serve` uses, so the two commands share their answers
/// and draw nothing twice.
#[test]
fn model_sheet_uses_the_folder_of_model_serve() {
    let Some(world) = isolated("model_sheet_uses_the_folder_of_model_serve") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    let folder = one_catalogue(&world);
    let pictures = picture_files(&folder);

    let out = world.root.join("sheet");
    let mut warnings = Warnings::new();
    let lines = cmd_sheet(
        &world.context(),
        &out,
        SheetArgs::default(),
        false,
        &mut warnings,
    )
    .expect("sheet");
    assert!(
        lines.iter().any(|line| line.starts_with("Sheet:")),
        "{lines:?}"
    );
    assert_eq!(one_catalogue(&world), folder, "the folder of the catalogue");
    assert_eq!(picture_files(&folder), pictures, "the pictures");
}

/// The lines of the versions in `lines`, such as `Version 2: 2 models, 12 of 12 pictures`.
fn versions(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.starts_with("Version "))
        .cloned()
        .collect()
}

/// The names of the pictures of a catalogue, as its folder stores them.
fn picture_files(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "webp"))
        .map(|path| {
            path.file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    found
}

/// The only folder of a catalogue in the cache.
fn one_catalogue(world: &World) -> PathBuf {
    let mut found = world.catalogues();
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

/// The reads of the free space until [`lose_lock`] removes the lock file; 0 for never.
static LOSE_AT: AtomicU64 = AtomicU64::new(0);
/// Whether that read then fails, so that the write of the version fails.
static LOSE_FAILS: AtomicBool = AtomicBool::new(false);

fn lose_lock(folder: &Path) -> std::io::Result<u64> {
    let left = LOSE_AT.load(Ordering::Relaxed);
    LOSE_AT.store(left.saturating_sub(1), Ordering::Relaxed);
    if left == 1 {
        fs::remove_file(folder.join("serve.lock"))?;
        if LOSE_FAILS.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("no free space to read"));
        }
    }
    Ok(1 << 50)
}

/// Loses the lock while the version after a complete run is written; with `fails`, the write fails too.
fn lose_the_lock_during_a_write(world: &World, fails: bool) {
    LOSE_FAILS.store(fails, Ordering::Relaxed);
    let mut run = Run::open(world, &[], Settings::default().with_free_space(lose_lock));
    run.update();
    run.take();
    let versions = world.catalogues()[0].join("versions");
    assert_eq!(names(&versions), ["1", "2"]);
    // the first read is that of the run before the versions, the second that of the write of the version
    LOSE_AT.store(2, Ordering::Relaxed);
    let mut lines = Vec::new();
    let error = run
        .serving
        .update(&mut |line| lines.push(line), &mut run.warnings)
        .expect_err("no lock")
        .to_string();
    assert_eq!(lines, Vec::<String>::new());
    assert!(error.contains("removed during the run"), "{error}");
    // nothing is removed by its path: another process can own the path now
    assert_eq!(names(&versions), ["1", "2", "3"]);
}

#[test]
fn a_lock_that_is_lost_during_a_write_publishes_nothing() {
    let Some(world) = isolated("a_lock_that_is_lost_during_a_write_publishes_nothing") else {
        return;
    };
    lose_the_lock_during_a_write(&world, false);
}

#[test]
fn a_write_that_fails_without_the_lock_removes_nothing() {
    let Some(world) = isolated("a_write_that_fails_without_the_lock_removes_nothing") else {
        return;
    };
    lose_the_lock_during_a_write(&world, true);
}

#[test]
fn a_failure_without_a_version_says_so_again() {
    let Some(world) = isolated("a_failure_without_a_version_says_so_again") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default().with_free_space(free));
    run.update();
    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.75)]);
    FREE.store(900_000_000, Ordering::Relaxed);
    run.check();
    run.check();
    let notes = run.notes();
    assert_eq!(
        notes
            .matches("the last version stays: not enough disk")
            .count(),
        1,
        "{notes}"
    );
    // the cache is lost: the same reason, but no version stays
    fs::remove_dir_all(world.cache.join("sheet")).expect("delete");
    run.check();
    run.check();
    let notes = run.notes();
    let none = "The update failed, and there is no version to serve: not enough disk";
    assert_eq!(notes.matches(none).count(), 1, "{notes}");
    assert_eq!(run.get("/").0, 404);
}

#[test]
fn a_leftover_folder_of_the_next_version_stops_nothing() {
    let Some(world) = isolated("a_leftover_folder_of_the_next_version_stops_nothing") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    run.take();
    // what a failed run left when it could not remove its folder
    let left = world.catalogues()[0].join("versions/3");
    write(&left.join("index.html"), b"half");
    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.25)]);
    run.check();
    run.check();
    assert_eq!(
        run.take(),
        [
            "Version 4: 2 models, 0 of 12 pictures",
            "Version 5: 2 models, 12 of 12 pictures",
        ]
    );
    assert!(!left.exists());
}

#[test]
fn an_entry_with_the_largest_number_leaves_room() {
    let Some(world) = isolated("an_entry_with_the_largest_number_leaves_room") else {
        return;
    };
    drop(Run::open(&world, &[], Settings::default()));
    let odd = format!("versions/{}", (1_u64 << 62) - 1);
    write(&world.catalogues()[0].join(odd), b"mine");
    let mut run = Run::open(&world, &[], Settings::default());
    run.take();
    run.update();
    assert_eq!(run.take()[0], "Version 1: 2 models, 0 of 12 pictures");
}

#[test]
fn a_number_without_room_is_left_alone() {
    let Some(world) = isolated("a_number_without_room_is_left_alone") else {
        return;
    };
    drop(Run::open(&world, &[], Settings::default()));
    let odd = world.catalogues()[0].join(format!("versions/{}", u64::MAX));
    write(&odd.join("sheet.json"), b"{\"files\":{}}");
    write(&odd.join("mine"), b"mine");
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    run.update();
    assert_eq!(run.get("/").0, 200);
    assert!(odd.join("mine").exists());
}

#[test]
fn a_link_in_place_of_the_catalogue_is_refused() {
    let Some(world) = isolated("a_link_in_place_of_the_catalogue_is_refused") else {
        return;
    };
    drop(Run::open(&world, &[], Settings::default()));
    let folder = world.catalogues()[0].clone();
    fs::remove_dir_all(&folder).expect("remove");
    let theirs = world.root.join("theirs");
    write(&theirs.join("versions/thesis/text.txt"), b"mine");
    write(&theirs.join("versions/7/text.txt"), b"mine");
    std::os::unix::fs::symlink(&theirs, &folder).expect("link");
    let open = || {
        let mut args = ServeArgs::default();
        args.listen = Some("127.0.0.1:0");
        Serving::open(
            world.context(),
            args,
            Settings::default(),
            &mut |_| {},
            &mut Warnings::new(),
        )
    };
    let error = open().err().expect("a link").to_string();
    assert!(error.contains("link"), "{error}");
    assert_eq!(tree(&theirs).len(), 2);

    // a link in place of the versions, then of the lock
    fs::remove_file(&folder).expect("remove");
    fs::create_dir(&folder).expect("mkdir");
    std::os::unix::fs::symlink(theirs.join("versions"), folder.join("versions")).expect("link");
    assert!(open().is_err());
    assert_eq!(tree(&theirs).len(), 2);
    fs::remove_file(folder.join("versions")).expect("remove");
    fs::remove_file(folder.join("serve.lock")).ok();
    std::os::unix::fs::symlink(world.root.join("outside"), folder.join("serve.lock"))
        .expect("link");
    assert!(open().is_err());
    assert!(!world.root.join("outside").exists());
}

#[test]
fn a_cache_folder_that_others_can_write_is_refused() {
    let Some(world) = isolated("a_cache_folder_that_others_can_write_is_refused") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    drop(run);
    let folder = world.catalogues()[0].clone();
    let versions = folder.join("versions");
    let version = names(&versions)
        .first()
        .map(|name| versions.join(name))
        .expect("a version");
    let open = || {
        let mut args = ServeArgs::default();
        args.listen = Some("127.0.0.1:0");
        Serving::open(
            world.context(),
            args,
            Settings::default(),
            &mut |_| {},
            &mut Warnings::new(),
        )
    };
    let sheets = world.cache.join("sheet");
    for prepared in [&sheets, &folder, &versions, &version] {
        set_mode(prepared, 0o777);
        let error = open().err().expect("others can write").to_string();
        assert!(error.contains("others can write to"), "{error}");
        assert!(prepared.exists());
        // a group, as with a umask of 002, is fine
        set_mode(prepared, 0o775);
        drop(open().expect("the group can write"));
    }
}

#[test]
fn only_versions_are_removed() {
    let Some(world) = isolated("only_versions_are_removed") else {
        return;
    };
    drop(Run::open(&world, &[], Settings::default()));
    let versions = world.catalogues()[0].join("versions");
    let theirs = world.root.join("theirs");
    write(&theirs.join("text.txt"), b"mine");
    for name in ["thesis/text.txt", "007/text.txt", "8"] {
        write(&versions.join(name), b"mine");
    }
    std::os::unix::fs::symlink(&theirs, versions.join("9")).expect("link");
    let mut run = Run::open(&world, &[], Settings::default());
    for _ in 0..3 {
        run.update();
    }
    for name in ["thesis/text.txt", "007/text.txt", "8", "9/text.txt"] {
        assert_eq!(fs::read(versions.join(name)).expect(name), b"mine");
    }
    assert_eq!(run.get("/").0, 200);
}

#[test]
fn a_deleted_cache_is_made_again() {
    let Some(world) = isolated("a_deleted_cache_is_made_again") else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    run.take();
    fs::remove_dir_all(world.cache.join("sheet")).expect("delete");
    run.check();
    assert!(!run.take().is_empty(), "{}", run.notes());
    assert!(run.notes().contains("removed"), "{}", run.notes());
    assert_eq!(run.get("/").0, 200);

    // another process takes the catalogue
    fs::remove_dir_all(world.cache.join("sheet")).expect("delete");
    let mut other = Run::open(&world, &[], Settings::default());
    other.update();
    run.check();
    run.check();
    assert_eq!(run.take(), Vec::<String>::new());
    let notes = run.notes();
    assert_eq!(notes.matches("serves this catalogue").count(), 1, "{notes}");
    assert_eq!(other.get("/").0, 200);
    drop(other);
    run.check();
    assert!(!run.take().is_empty(), "{}", run.notes());
    assert_eq!(run.get("/").0, 200);
}

/// The lines of the stdout of a serve, with a limit against a hang.
struct Served {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Served {
    /// Reads the lines of `output` of the process `child`.
    fn new(child: Child, output: impl std::io::Read + Send + 'static) -> Served {
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                if sender.send(line.expect("line")).is_err() {
                    break;
                }
            }
        });
        Served { child, lines }
    }

    fn line(&self) -> String {
        self.lines.recv_timeout(HANG).expect("a line")
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        // it runs until it is stopped
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn serve_prints_its_address_and_the_versions() {
    let tmp = tempfile::tempdir().expect("tmp");
    let world = World::new(tmp.path());
    let mut child = world
        .serve_command(&["--listen", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("run");
    let stdout = child.stdout.take().expect("stdout");
    let served = Served::new(child, stdout);
    let first = served.line();
    let address = first
        .strip_prefix("Serving http://")
        .and_then(|rest| rest.strip_suffix('/'))
        .unwrap_or_else(|| panic!("{first}"));
    let address: SocketAddr = address.parse().expect("address");
    assert_ne!(address.port(), 0);
    assert_eq!(served.line(), "Version 1: 2 models, 0 of 12 pictures");
    assert_eq!(served.line(), "Version 2: 2 models, 12 of 12 pictures");
    let (status, body) = get(address, "/");
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&body).contains("Building models"));
}

#[test]
fn each_run_names_its_new_warnings_and_the_number_of_the_others() {
    let Some(world) = isolated("each_run_names_its_new_warnings_and_the_number_of_the_others")
    else {
        return;
    };
    let damaged = |count: usize| {
        let names: Vec<String> = (0..count).map(|at| format!("d{at:02}.p3d")).collect();
        let entries: Vec<(&str, &[u8])> =
            names.iter().map(|n| (n.as_str(), &b"ODOL"[..])).collect();
        write(
            &world.game.join("Addons/damaged.pbo"),
            &support::raw_pbo(&entries, &[("prefix", "dz\\structures\\bad")]),
        );
    };
    damaged(12);
    let mut run = Run::open(&world, &[], Settings::default());
    // the limit of this sink must not be that of the server
    run.warnings.unlimited();
    let of_models = |notes: &str| {
        notes
            .lines()
            .filter(|line| line.ends_with("[sheet-model]"))
            .count()
    };
    let suppressed = |notes: &str| {
        notes
            .lines()
            .filter(|line| line.contains("of type \"sheet-model\""))
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    run.update();
    let first = run.notes();
    assert_eq!(of_models(&first), 10, "{first}");
    assert_eq!(suppressed(&first).len(), 1, "{first}");
    assert!(suppressed(&first)[0].contains("2 warnings"), "{first}");
    // nothing new: nothing is said
    run.update();
    assert_eq!(run.notes(), first);
    // one more model: its warning is given, although ten of this name were given before
    damaged(13);
    run.update();
    let third = run.notes();
    assert_eq!(of_models(&third), 11, "{third}");
    assert!(third.contains("d12.p3d"), "{third}");
    assert_eq!(suppressed(&third).len(), 1, "{third}");
}

/// The files and folders below `dir` that all users can write to.
fn open_for_all(dir: &Path) -> Vec<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let mut found = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(path) = todo.pop() {
        let meta = fs::symlink_metadata(&path).expect("metadata");
        if meta.permissions().mode() & 0o002 != 0 {
            found.push(path.clone());
        }
        if meta.is_dir() {
            todo.extend(
                fs::read_dir(&path)
                    .expect("folder")
                    .map(|e| e.expect("entry").path()),
            );
        }
    }
    found
}

#[test]
fn serve_makes_nothing_that_all_users_can_write_to() {
    let tmp = tempfile::tempdir().expect("tmp");
    let world = World::new(tmp.path());
    let names: Vec<String> = (0..12).map(|at| format!("d{at:02}.p3d")).collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"ODOL"[..])).collect();
    write(
        &world.game.join("Addons/damaged.pbo"),
        &support::raw_pbo(&entries, &[("prefix", "dz\\structures\\bad")]),
    );
    let serve = world.serve_command(&["--listen", "127.0.0.1:0"]);
    // the same command, started with a umask that takes no bit
    let mut command = world.command(Path::new("sh"));
    command
        .args(["-c", "umask 0; exec \"$0\" \"$@\""])
        .arg(serve.get_program())
        .args(serve.get_args())
        .stdin(Stdio::null());
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run");
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");
    let served = Served::new(child, stdout);
    assert!(served.line().starts_with("Serving "));
    assert!(served.line().starts_with("Version 1: "));
    assert!(served.line().starts_with("Version 2: "));
    // the run says at its end how many warnings it did not give: the server gives each run its own limit
    let (sender, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        let line = lines.recv_timeout(HANG).expect("the number of the others");
        if line.contains("2 warnings of type \"sheet-model\" were suppressed") {
            break;
        }
    }
    assert_eq!(open_for_all(&world.cache), Vec::<PathBuf>::new());
}

#[test]
fn a_stored_picture_that_all_can_write_to_is_closed_for_a_version() {
    let Some(world) = isolated("a_stored_picture_that_all_can_write_to_is_closed_for_a_version")
    else {
        return;
    };
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    drop(run);
    let folder = world.catalogues()[0].clone();
    let pictures = fs::read_dir(&folder).expect("folder");
    let pictures: Vec<PathBuf> = pictures
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "webp"))
        .collect();
    assert_ne!(pictures, Vec::<PathBuf>::new());
    for picture in pictures {
        set_mode(&picture, 0o666);
    }
    fs::remove_dir_all(folder.join("versions")).expect("remove");
    let mut run = Run::open(&world, &[], Settings::default());
    run.update();
    assert_eq!(
        open_for_all(&folder.join("versions")),
        Vec::<PathBuf>::new()
    );
}
