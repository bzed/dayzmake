//! The developer tool `examples/building-corrections`, on a synthetic install.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "tests; a failure is the point"
)]

#[path = "../crates/dayzmake-core/tests/support/house.rs"]
mod house;
#[path = "../crates/dayzmake-core/tests/support/house_mlod.rs"]
mod house_mlod;
#[path = "../examples/building-corrections/work.rs"]
mod work;

use std::fs::{self, File};
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use dayzmake_core::building::{KindOptions, Meshes, building_shape, fingerprint, kind};
use dayzmake_core::index::cache::CacheOptions;
use dayzmake_core::index::load::{LoadOptions, Loaded, load};
use dayzmake_core::index::steam::Branch;
use dayzmake_core::odol::RESOLUTION_GEOMETRY;
use dayzmake_core::p3d::P3D;
use dayzmake_core::pbo::PBO;
use dayzmake_core::warning::Warnings;
use tempfile::TempDir;

const OTHER: &str = "1:0000000000000000000000000000000000000000";
const BUILD: &str = "stable 222";

fn path(name: &str) -> String {
    format!(r"dz\structures\residential\houses\{name}.p3d")
}

/// The house as an MLOD model, with a visual LOD like its collision mesh, so that it has pictures.
fn model() -> Vec<u8> {
    let bytes = house_mlod::mlod(&house::house());
    let mut model = P3D::read(&mut Cursor::new(bytes)).unwrap();
    let mut visual = model
        .lods
        .iter()
        .find(|lod| lod.resolution == RESOLUTION_GEOMETRY)
        .unwrap()
        .clone();
    visual.resolution = 1.0;
    visual.taggs.clear();
    model.lods.push(visual);
    let mut bytes = Vec::new();
    model.write(&mut bytes).unwrap();
    bytes
}

struct Install {
    tmp: TempDir,
    loaded: Loaded,
    /// The fingerprint of each model of the install; all are the same house.
    print: String,
}

impl Install {
    /// A game with the same house at each of `models`.
    fn new(models: &[&str]) -> Self {
        Self::of(models, &model())
    }

    /// A game with the model `bytes` at each of `models`.
    fn of(models: &[&str], bytes: &[u8]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        fs::create_dir_all(game.join("addons")).unwrap();
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let write = |name: &str, prefix: &str, entries: &[(String, Vec<u8>)]| {
            let mut pbo = PBO::new();
            pbo.set_header_extension("prefix", prefix);
            for (entry, data) in entries {
                pbo.insert_entry(entry.as_str(), data.clone()).unwrap();
            }
            let file = game.join("addons").join(name);
            pbo.write(&mut File::create(file).unwrap()).unwrap();
        };
        let config = b"class CfgVehicles { class House; class Land_A : House \
            { scope = 2; model = \"\\dz\\structures\\residential\\houses\\a.p3d\"; }; };";
        write(
            "config.pbo",
            "dz\\cfg",
            &[("config.cpp".to_string(), config.to_vec())],
        );
        let files: Vec<_> = models
            .iter()
            .map(|name| (format!("residential\\houses\\{name}.p3d"), bytes.to_vec()))
            .collect();
        write("s.pbo", "dz\\structures", &files);
        let cache = CacheOptions::new(tmp.path().join("cache"), "test");
        let options = LoadOptions::new(cache, Branch::Stable, "stable build 222");
        let loaded = load(&game, &[], &options, &mut Warnings::new()).unwrap();
        let meshes = Meshes::read(bytes).ok().flatten();
        let print = meshes.map_or_else(String::new, |meshes| fingerprint(&meshes).to_string());
        Self { tmp, loaded, print }
    }

    fn data(&self, text: &str) -> PathBuf {
        let file = self.tmp.path().join("corrections.toml");
        fs::write(&file, text).unwrap();
        file
    }
}

fn stable(install: &Install, data: &Path) -> Result<work::Status, Error> {
    work::status(&install.loaded, data, Branch::Stable, &mut Warnings::new())
}

/// `show` of the model `name` into `folder`, as one text.
fn show(install: &Install, data: &Path, name: &str, folder: &Path) -> Result<String, Error> {
    let options = work::ShowOptions {
        folder: Some(folder.to_path_buf()),
        size: None,
    };
    let lines = work::show(&install.loaded, data, name, &options, &mut Warnings::new())?;
    Ok(lines.join("\n"))
}

/// The category that the rules give the house at `name`.
fn computed_category(name: &str) -> &'static str {
    let meshes = Meshes::read(&model()).unwrap().unwrap();
    let shape = building_shape(&meshes).unwrap().unwrap();
    kind(&path(name), &shape, &KindOptions::default())
        .category
        .key()
}

fn entry(name: &str, print: &str, lines: &str) -> String {
    format!(
        "[model.'{}']\nmade_for = [{{ fingerprint = \"{print}\", build = \"stable 111\" }}]\n{lines}\n",
        path(name)
    )
}

fn reviewed(name: &str, print: &str) -> String {
    format!(
        "'{}' = [{{ fingerprint = \"{print}\", build = \"stable 111\" }}]\n",
        path(name)
    )
}

#[test]
fn status_lists_each_kind_once() {
    let install = Install::new(&["a", "b", "c", "d", "e"]);
    let category = computed_category("c");
    let data = install.data(&format!(
        "{}{}{}{}[reviewed]\n{}",
        entry("a", &install.print, "exclude = true"),
        entry("b", OTHER, "exclude = true"),
        entry("c", &install.print, &format!("category = \"{category}\"")),
        entry("gone", OTHER, "exclude = true"),
        reviewed("e", &install.print),
    ));
    let status = stable(&install, &data).unwrap();
    assert_eq!(status.outdated, [path("b")]);
    assert_eq!(status.not_reviewed, [path("d")]);
    assert_eq!(status.without_effect, [path("c")]);
    assert_eq!(status.missing, [path("gone")]);
    assert_eq!(status.unreadable, Vec::<String>::new());
    assert_eq!(status.current, 2);
    assert_eq!(status.exit_status(), 1);
    let text = status.text();
    assert_eq!(text.last().unwrap(), "4 to do");
    assert!(text.contains(&format!("  {}", path("d"))), "{text:?}");
    let json: serde_json::Value = serde_json::from_str(&status.json()).unwrap();
    assert_eq!(json["todo"], 4);
    assert_eq!(json["current"], 2);
    assert_eq!(json["not_reviewed"][0], path("d"));
    assert_eq!(json["without_effect"][0], path("c"));
}

#[test]
fn status_with_nothing_to_do_and_of_a_changed_review() {
    let install = Install::new(&["a", "b"]);
    let data = install.data(&format!(
        "{}[reviewed]\n{}",
        entry("a", &install.print, "exclude = true"),
        reviewed("b", &install.print),
    ));
    let status = stable(&install, &data).unwrap();
    assert_eq!(status.exit_status(), 0);
    assert_eq!(status.text().last().unwrap(), "0 to do");

    let data = install.data(&format!(
        "{}[reviewed]\n{}",
        entry("a", &install.print, "exclude = true"),
        reviewed("b", OTHER),
    ));
    let status = stable(&install, &data).unwrap();
    assert_eq!(status.not_reviewed, [path("b")]);
}

#[test]
fn accept_adds_the_fingerprint_and_keeps_every_other_byte() {
    let install = Install::new(&["a"]);
    let before = format!(
        "# top\n\n# why\n[model.'{}']\nmade_for = [{{ fingerprint = \"{OTHER}\", build = \"stable 111\" }}]   # old\ncategory = \"shed\"  # kept\n\n[reviewed]\n",
        path("a")
    );
    let data = install.data(&before);
    work::accept(&install.loaded, &data, &["Land_A".to_string()], BUILD).unwrap();
    let after = before.replace(
        &format!("fingerprint = \"{OTHER}\", build = \"stable 111\""),
        &format!("fingerprint = \"{}\", build = \"{BUILD}\"", install.print),
    );
    assert_eq!(fs::read_to_string(&data).unwrap(), after);
    // a second time changes nothing
    work::accept(&install.loaded, &data, &[path("a")], "stable 333").unwrap();
    assert_eq!(fs::read_to_string(&data).unwrap(), after);
}

#[test]
fn accept_keeps_the_fingerprint_of_the_other_branch() {
    let install = Install::new(&["a"]);
    let experimental = format!("{{ fingerprint = \"{OTHER}\", build = \"experimental 5\" }}");
    let before = format!(
        "[model.'{}']\nmade_for = [{experimental}]\nexclude = true\n",
        path("a")
    );
    let data = install.data(&before);
    work::accept(&install.loaded, &data, &[path("a")], BUILD).unwrap();
    let new = format!(
        "{{ fingerprint = \"{}\", build = \"{BUILD}\" }}",
        install.print
    );
    assert_eq!(
        fs::read_to_string(&data).unwrap(),
        before.replace(&experimental, &format!("{experimental}, {new}"))
    );
}

#[test]
fn accept_of_a_model_without_a_correction_goes_to_reviewed() {
    let install = Install::new(&["a", "b"]);
    let before = format!(
        "# top\n{}[reviewed]\n{}",
        entry("a", &install.print, "exclude = true"),
        reviewed("z", OTHER)
    );
    let data = install.data(&before);
    let lines = work::accept(&install.loaded, &data, &[path("b")], BUILD).unwrap();
    assert!(lines[0].contains("reviewed"), "{lines:?}");
    let line = format!(
        "'{}' = [{{ fingerprint = \"{}\", build = \"{BUILD}\" }}]\n",
        path("b"),
        install.print
    );
    assert_eq!(
        fs::read_to_string(&data).unwrap(),
        format!("{before}{line}")
    );

    // a file without the table gets it
    let data = install.data("# top\n");
    work::accept(&install.loaded, &data, &[path("b")], BUILD).unwrap();
    let text = fs::read_to_string(&data).unwrap();
    assert!(text.starts_with("# top\n"), "{text}");
    assert!(
        text.contains("[reviewed]\n") && text.contains(&line),
        "{text}"
    );
}

#[test]
fn accept_of_an_unknown_model_changes_nothing() {
    let install = Install::new(&["a"]);
    let before = "[reviewed]\n";
    let data = install.data(before);
    let names = [path("a"), path("nothing")];
    let why = work::accept(&install.loaded, &data, &names, BUILD).unwrap_err();
    assert!(why.to_string().contains("nothing"), "{why}");
    assert_eq!(fs::read_to_string(&data).unwrap(), before);
}

#[test]
fn accept_without_a_model_is_an_error() {
    let args = |list: &[&str]| {
        let list: Vec<String> = list.iter().map(ToString::to_string).collect();
        work::Args::parse(&list)
    };
    let why = args(&["accept"]).unwrap_err();
    assert!(why.to_string().contains("accept"), "{why}");
    assert!(args(&[]).is_err());
    assert!(args(&["show"]).is_err());
    assert!(args(&["status", "x"]).is_err());
    assert!(args(&["--dayz"]).is_err());
    let parsed = args(&["--experimental", "--dayz", "d", "status", "--json"]).unwrap();
    assert!(parsed.experimental);
    assert_eq!(parsed.command, work::Command::Status { json: true });
    let parsed = args(&["--data", "f", "show", "m", "out"]).unwrap();
    assert_eq!(parsed.data, Some(PathBuf::from("f")));
    assert_eq!(
        parsed.command,
        work::Command::Show {
            model: "m".to_string(),
            folder: Some(PathBuf::from("out"))
        }
    );
}

#[test]
fn show_writes_the_plan_with_and_without_the_correction_and_six_pictures() {
    let install = Install::new(&["a"]);
    let data = install.data(&entry(
        "a",
        OTHER,
        "entrances = [{ at = [0.0, 9.0], dir = [0, 1], width = 3.0, kind = \"opening\" }]",
    ));
    let folder = install.tmp.path().join("show");
    let text = show(&install, &data, "Land_A", &folder).unwrap();
    assert!(text.contains("outdated"), "{text}");
    assert!(
        text.contains("at = [0.00, 9.00], dir = [0.000, 1.000], width = 3.00"),
        "{text}"
    );
    assert!(text.contains("kind = \"door\""), "{text}");
    let read = |name: &str| {
        let file = folder.join(name);
        dayzmake_core::image::open(&file)
            .unwrap_or_else(|why| panic!("{name}: {why}"))
            .to_rgba8()
    };
    let (with, without) = (read("plan.png"), read("plan-computed.png"));
    assert_eq!(with.dimensions(), (1024, 1024));
    assert_eq!(without.dimensions(), (1024, 1024));
    assert_ne!(with, without);
    for shot in ["front", "right", "back", "left", "angled", "angled_back"] {
        assert_eq!(read(&format!("{shot}.png")).dimensions(), (400, 400));
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 8);
}

#[test]
fn a_new_entry_needs_no_fingerprint_until_accept() {
    let install = Install::new(&["a", "b"]);
    let new = |name: &str| format!("[model.'{}']\nexclude = true  # why\n", path(name));
    let before = format!("{}\n{}\n[reviewed]\n", new("a"), new("b"));
    let data = install.data(&before);
    let status = stable(&install, &data).unwrap();
    assert_eq!(status.outdated, [path("a"), path("b")]);
    work::accept(&install.loaded, &data, &[path("a")], BUILD).unwrap();
    let made_for = format!(
        "made_for = [{{ fingerprint = \"{}\", build = \"{BUILD}\" }}]\n",
        install.print
    );
    let header = format!("[model.'{}']\n", path("a"));
    let after = before.replace(&header, &format!("{header}{made_for}"));
    assert_eq!(fs::read_to_string(&data).unwrap(), after);
}

/// A closed room of 8 m x 8 m: another building than the house.
fn room() -> Vec<u8> {
    let walls = [
        house::wall(-4.0, -4.0, 4.0, -4.0),
        house::wall(-4.0, 4.0, 4.0, 4.0),
        house::wall(-4.0, -4.0, -4.0, 4.0),
        house::wall(4.0, -4.0, 4.0, 4.0),
    ];
    house_mlod::mlod(&house::model(&walls, &[], &[]))
}

fn version(print: &str, build: &str) -> String {
    format!("{{ fingerprint = \"{print}\", build = \"{build}\" }}")
}

/// An experimental build becomes the stable one, and then a new experimental build changes the model.
#[test]
fn accept_after_a_promotion_keeps_the_stable_model() {
    let promoted = Install::new(&["a"]);
    let header = format!("[model.'{}']\nmade_for = [", path("a"));
    let data = promoted.data(&format!(
        "{header}{}, {}]\nexclude = true\n",
        version(OTHER, "stable 1"),
        version(&promoted.print, "experimental 2")
    ));
    let status = stable(&promoted, &data).unwrap();
    assert_eq!(status.other_branch, [path("a")]);
    assert_eq!((status.current, status.todo()), (0, 1));
    assert_eq!(status.outdated, Vec::<String>::new());
    // no work on the experimental branch
    let status = work::status(
        &promoted.loaded,
        &data,
        Branch::Experimental,
        &mut Warnings::new(),
    );
    assert_eq!(status.unwrap().todo(), 0);

    work::accept(&promoted.loaded, &data, &[path("a")], BUILD).unwrap();
    assert_eq!(
        fs::read_to_string(&data).unwrap(),
        format!(
            "{header}{}, {}]\nexclude = true\n",
            version(&promoted.print, BUILD),
            version(&promoted.print, "experimental 2")
        )
    );
    assert_eq!(stable(&promoted, &data).unwrap().todo(), 0);

    let next = Install::of(&["a"], &room());
    work::accept(&next.loaded, &data, &[path("a")], "experimental 9").unwrap();
    assert_eq!(
        fs::read_to_string(&data).unwrap(),
        format!(
            "{header}{}, {}]\nexclude = true\n",
            version(&promoted.print, BUILD),
            version(&next.print, "experimental 9")
        )
    );
    assert_eq!(stable(&promoted, &data).unwrap().todo(), 0);
}

#[test]
fn accept_says_when_the_other_branch_keeps_values_of_another_version() {
    let install = Install::new(&["a", "b"]);
    let entry = |name: &str, lines: &str| {
        format!(
            "[model.'{}']\nmade_for = [{}]\n{lines}\n",
            path(name),
            version(OTHER, "experimental 2")
        )
    };
    let data = install.data(&format!(
        "{}{}",
        entry("a", "entrances = []"),
        entry("b", "category = \"shed\"")
    ));
    let lines = work::accept(&install.loaded, &data, &[path("a"), path("b")], BUILD).unwrap();
    let notes: Vec<_> = lines.iter().filter(|l| l.starts_with("note:")).collect();
    assert_eq!(notes.len(), 1, "{lines:?}");
    assert!(
        notes[0].contains("a.p3d") && notes[0].contains("experimental 2"),
        "{notes:?}"
    );
}

#[test]
fn a_model_that_cannot_be_read_says_why() {
    // a model without a Geometry LOD
    let mut model = P3D::read(&mut Cursor::new(model())).unwrap();
    model
        .lods
        .retain(|lod| lod.resolution.total_cmp(&1.0).is_eq());
    let mut bytes = Vec::new();
    model.write(&mut bytes).unwrap();
    let install = Install::of(&["a"], &bytes);
    let data = install.data("");
    let why = show(&install, &data, &path("a"), &install.tmp.path().join("s")).unwrap_err();
    assert!(why.to_string().contains("has no collision mesh"), "{why}");

    // a coordinate of the Geometry LOD that no reader takes
    let mut model = P3D::read(&mut Cursor::new(self::model())).unwrap();
    model.lods[0].points[0].coords.0 = 5000.0;
    let mut bytes = Vec::new();
    model.write(&mut bytes).unwrap();
    let install = Install::of(&["a"], &bytes);
    let data = install.data("");
    let why = show(&install, &data, &path("a"), &install.tmp.path().join("s")).unwrap_err();
    assert!(why.to_string().contains("1000"), "{why}");
    let why = work::accept(&install.loaded, &data, &[path("a")], BUILD).unwrap_err();
    assert!(why.to_string().contains("1000"), "{why}");
}

#[test]
fn status_names_the_values_that_an_entry_does_not_need() {
    let install = Install::new(&["a"]);
    let category = computed_category("a");
    let data = install.data(&entry(
        "a",
        &install.print,
        &format!("category = \"{category}\"\nstoreys = 1\nexclude = true"),
    ));
    let status = stable(&install, &data).unwrap();
    assert_eq!((status.current, status.todo()), (1, 0));
    assert_eq!(status.redundant, [(path("a"), vec!["category", "storeys"])]);
    let text = status.text();
    assert!(
        text.iter().any(|l| l.ends_with("category, storeys")),
        "{text:?}"
    );
    let json: serde_json::Value = serde_json::from_str(&status.json()).unwrap();
    assert_eq!(json["redundant"][0]["fields"][1], "storeys");
}

#[test]
fn accept_reads_a_commented_reviewed_table_without_entries() {
    let install = Install::new(&["a"]);
    let before = "# top\n[reviewed]  # none yet\n";
    let data = install.data(before);
    work::accept(&install.loaded, &data, &[path("a")], BUILD).unwrap();
    let line = format!("'{}' = [{}]\n", path("a"), version(&install.print, BUILD));
    assert_eq!(
        fs::read_to_string(&data).unwrap(),
        format!("{before}{line}")
    );
}

#[test]
fn show_without_an_entry_has_one_plan_and_no_old_pictures() {
    let install = Install::new(&["a"]);
    let data = install.data("");
    let folder = install.tmp.path().join("s");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plan-computed.png"), b"old").unwrap();
    fs::write(folder.join("mine.png"), b"kept").unwrap();
    let text = show(&install, &data, &path("a"), &folder).unwrap();
    assert!(
        !text.contains("with the entry") && !text.contains("plan-computed"),
        "{text}"
    );
    assert!(text.contains("category: "), "{text}");
    assert!(!folder.join("plan-computed.png").exists());
    assert!(folder.join("plan.png").exists() && folder.join("mine.png").exists());
}

#[test]
fn show_takes_a_picture_size_and_a_folder_for_each_path() {
    let install = Install::new(&["a"]);
    let data = install.data("");
    let options = work::ShowOptions {
        folder: Some(install.tmp.path().join("s")),
        size: Some(640),
    };
    work::show(
        &install.loaded,
        &data,
        &path("a"),
        &options,
        &mut Warnings::new(),
    )
    .unwrap();
    let front = dayzmake_core::image::open(install.tmp.path().join("s/front.png")).unwrap();
    assert_eq!(front.to_rgba8().dimensions(), (640, 640));

    assert_eq!(
        work::folder_name(r"dz\structures\a\x.p3d"),
        "dz_structures_a_x"
    );
    assert_ne!(
        work::folder_name(r"dz\structures\a\x.p3d"),
        work::folder_name(r"dz\structures_bliss\a\x.p3d")
    );
    let args = |list: &[&str]| {
        let list: Vec<String> = list.iter().map(ToString::to_string).collect();
        work::Args::parse(&list)
    };
    assert_eq!(
        args(&["--size", "640", "show", "m"]).unwrap().size,
        Some(640)
    );
    assert!(args(&["--size", "5", "show", "m"]).is_err());
    assert!(args(&["--size", "x", "show", "m"]).is_err());
    assert!(args(&["--size", "640", "status"]).is_err());
}

#[test]
fn accept_finds_an_entry_that_is_written_with_slashes() {
    let install = Install::new(&["a", "b"]);
    let slashes = |name: &str| path(name).replace('\\', "/");
    let before = format!(
        "[model.'{}']\nmade_for = [{{ fingerprint = \"{OTHER}\", build = \"stable 111\" }}]\nexclude = true\n\n\
         [reviewed]\n'{}' = [{{ fingerprint = \"{OTHER}\", build = \"stable 111\" }}]\n",
        slashes("a"),
        slashes("b")
    );
    let data = install.data(&before);
    work::accept(&install.loaded, &data, &[path("a"), path("b")], BUILD).unwrap();
    // the paths stay as they are written, and no second entry is added
    let old = format!("fingerprint = \"{OTHER}\", build = \"stable 111\"");
    let new = format!("fingerprint = \"{}\", build = \"{BUILD}\"", install.print);
    assert_eq!(
        fs::read_to_string(&data).unwrap(),
        before.replace(&old, &new)
    );
}

#[test]
fn the_folder_of_show_is_new_for_each_call() {
    let tmp = tempfile::tempdir().unwrap();
    let make = || work::new_folder(tmp.path(), &path("a")).unwrap();
    let (first, second) = (make(), make());
    assert_ne!(first, second);
    for folder in [first, second] {
        assert!(folder.is_dir());
        assert_eq!(folder.parent(), Some(tmp.path()));
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(&format!(
            "building-corrections-{}-",
            work::folder_name(&path("a"))
        )));
    }
}
