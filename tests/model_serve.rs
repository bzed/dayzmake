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
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use dayzmake::api::ApiContext;
use dayzmake::api::steam::Branch;
use dayzmake::commands::model_serve::{Action, ServeArgs, Serving, Settings, Watch};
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

/// The synthetic house, stretched by `scale`.
fn model(scale: f32) -> Vec<u8> {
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
    p3d.lods.insert(0, visual);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).expect("write MLOD");
    bytes
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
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
        let bytes: Vec<(&str, Vec<u8>)> = models
            .iter()
            .map(|(name, scale)| (*name, model(*scale)))
            .collect();
        let entries: Vec<(&str, &[u8])> = bytes.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        write(
            &self.game.join("Addons/structures.pbo"),
            &support::raw_pbo(&entries, &[("prefix", "dz\\structures\\res")]),
        );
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
        let mut args = ServeArgs::default();
        args.listen = Some("127.0.0.1:0");
        args.names = names;
        let mut lines = Vec::new();
        let mut warnings = Warnings::new();
        let serving = Serving::open(
            world.context(),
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

/// The path of a file of the folder `folder` of the sheet, as the index page of the group names it.
fn link_of(page: &str, folder: &str) -> String {
    let start = page.find(&format!("{folder}/")).expect("a link");
    let end = page[start..].find('"').expect("its end");
    format!("/{}", &page[start..start + end])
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
    let picture = link_of(&index, "img");
    let (status, bytes) = run.get(&picture);
    assert_eq!(status, 200);
    let last = world.catalogues()[0].join("versions/2");
    let page = fs::read(last.join("index.html")).expect("page");
    // a download that runs while the next versions are written
    let mut download = TcpStream::connect(run.serving.address()).expect("connect");
    download.set_read_timeout(Some(HANG)).expect("timeout");
    write!(
        download,
        "GET {picture} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
    )
    .expect("request");
    let mut start = [0; 12];
    download.read_exact(&mut start).expect("start");

    world.structures(&[("a.p3d", 1.5), ("b.p3d", 1.25)]);
    run.check();
    assert_eq!(
        run.take(),
        Vec::<String>::new(),
        "the files can still change"
    );
    // while the version after version 2 is the current one, a visitor of version 2 still finds its files
    let address = run.serving.address();
    let (mut lines, mut found) = (Vec::new(), Vec::new());
    run.serving.check(
        &mut |line| {
            if line.starts_with("Version 3") {
                found.push((get(address, &picture), get(address, "/").1));
            }
            lines.push(line);
        },
        &mut run.warnings,
    );
    assert_eq!(
        lines,
        [
            "Version 3: 2 models, 0 of 12 pictures",
            "Version 4: 2 models, 12 of 12 pictures",
        ]
    );
    assert_eq!(found[0].0, (200, bytes.clone()));
    assert_ne!(found[0].1, page);
    let mut rest = Vec::new();
    download.read_to_end(&mut rest).expect("rest");
    assert!(rest.ends_with(&bytes));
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
    assert_eq!(folders(&versions), [versions.join("3"), versions.join("4")]);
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
