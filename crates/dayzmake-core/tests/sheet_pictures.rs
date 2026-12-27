//! The pictures of a sheet: what is drawn, and what is drawn again.
#![cfg(all(feature = "index", feature = "render"))]
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests; a failure is the point"
)]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dayzmake_core::image::{self, DynamicImage, Rgba, RgbaImage};
use dayzmake_core::index::cache::CacheOptions;
use dayzmake_core::index::load::{LoadOptions, Loaded, load};
use dayzmake_core::index::mods::{ModSource, ModSpec, resolve_mod};
use dayzmake_core::index::steam::Branch;
use dayzmake_core::p3d::{Face, LOD, P3D, Point, ProxyPlacement, Tagg, Vertex};
use dayzmake_core::paa::{Paa, PaaFormat};
use dayzmake_core::pbo::PBO;
use dayzmake_core::render::RenderOptions;
use dayzmake_core::sheet::{
    ModelRecord, PictureOptions, PictureState, SheetOptions, Shot, UnusedOptions,
    remove_unused_pictures, sheet,
};
use dayzmake_core::warning::{Warning, Warnings};
use tempfile::TempDir;

const RED: [u8; 4] = [220, 20, 20, 255];
const GREEN: [u8; 4] = [20, 220, 20, 255];
const BLUE: [u8; 4] = [20, 20, 220, 255];

fn write_pbo(root: &Path, name: &str, prefix: &str, entries: &[(&str, &[u8])]) -> PathBuf {
    let mut pbo = PBO::new();
    pbo.set_header_extension("prefix", prefix);
    for (entry, data) in entries {
        pbo.insert_entry(*entry, data.to_vec()).unwrap();
    }
    let dir = root.join("addons");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    pbo.write(&mut File::create(&path).unwrap()).unwrap();
    path
}

fn paa(colour: [u8; 4]) -> Vec<u8> {
    let image = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba(colour)));
    let paa = Paa::from_dynamic_image(&image, PaaFormat::Dxt5).unwrap();
    let mut bytes = Cursor::new(Vec::new());
    paa.write(&mut bytes).unwrap();
    bytes.into_inner()
}

/// A face of these corners.
fn add_face(lod: &mut LOD, corners: &[[f32; 3]], texture: &str) {
    let mut face = Face::new();
    for corner in corners {
        let mut point = Point::new();
        point.coords = (corner[0], corner[1], corner[2]);
        lod.points.push(point);
        let mut vertex = Vertex::new();
        vertex.point_index = u32::try_from(lod.points.len() - 1).unwrap();
        face.vertices.push(vertex);
    }
    texture.clone_into(&mut face.texture);
    lod.faces.push(face);
}

/// An MLOD model of 2 m x 2 m with the texture, selected as `camo`. The face points to -z; `proxy` adds a proxy
/// of this model at x = 3 m.
fn model(texture: &str, proxy: Option<&str>) -> Vec<u8> {
    let mut lod = LOD::new(1.0);
    lod.face_normals.push((0.0, 0.0, -1.0));
    add_face(
        &mut lod,
        &[
            [0.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [2.0, 2.0, 0.0],
            [2.0, 0.0, 0.0],
        ],
        texture,
    );
    let points = lod.points.len();
    let mut data = vec![0; points + 1];
    data[points] = 1;
    lod.taggs.push(Tagg::new(1, "camo", data));
    if let Some(proxy) = proxy {
        let placement = ProxyPlacement::at([3.0, 0.0, 0.0]).with_size(1.0);
        lod.add_proxy(&format!("\\{proxy}"), 1, &placement).unwrap();
    }
    let mut p3d = P3D::new(257);
    p3d.lods.push(lod);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    bytes
}

/// [`model`] without a proxy, with a small face at x = 3 m that is not in `camo`.
fn lopsided() -> Vec<u8> {
    let mut p3d = P3D::read(&mut Cursor::new(model("dz\\data\\wall_co.paa", None))).unwrap();
    let lod = &mut p3d.lods[0];
    add_face(
        lod,
        &[[3.0, 0.0, 0.0], [3.0, 1.0, 0.0], [4.0, 0.0, 0.0]],
        "dz\\data\\wall_co.paa",
    );
    let points = lod.points.len();
    let mut data = vec![0; points + lod.faces.len()];
    data[points] = 1;
    lod.taggs[0] = Tagg::new(1, "camo", data);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    bytes
}

const CONFIG: &str = r#"
class CfgVehicles {
    class House { scope = 0; };
    class Land_Wall : House { scope = 2; model = "\dz\walls\wall.p3d"; };
    class Land_Other : House { scope = 2; model = "\dz\other\other.p3d"; };
    class Land_Skin_A : House {
        scope = 0;
        model = "\dz\walls\skin.p3d";
        hiddenSelections[] = {"camo"};
        hiddenSelectionsTextures[] = {"dz\data\red_co.paa"};
    };
    class Land_Skin_B : Land_Skin_A {
        scope = 2;
        reversed = 1;
        hiddenSelectionsTextures[] = {"dz\data\green_co.paa"};
    };
    class Land_Skin_C : Land_Skin_A { scope = 2; hiddenSelectionsTextures[] = {"dz\data\blue_co.paa"}; };
};
"#;

struct Install {
    tmp: TempDir,
    game: PathBuf,
    pictures: PathBuf,
}

impl Install {
    /// The wall has the texture `dz\data\wall_co.paa`, the other model `dz\late\late_co.paa`, which is in no PBO
    /// yet.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        write_pbo(
            &game,
            "config.pbo",
            "dz\\cfg",
            &[("config.cpp", CONFIG.as_bytes())],
        );
        write_pbo(
            &game,
            "walls.pbo",
            "dz\\walls",
            &[
                (
                    "wall.p3d",
                    &model("dz\\data\\wall_co.paa", Some("dz\\data\\crate")),
                ),
                ("skin.p3d", &lopsided()),
            ],
        );
        write_pbo(
            &game,
            "other.pbo",
            "dz\\other",
            &[("other.p3d", &model("dz\\late\\late_co.paa", None))],
        );
        write_pbo(
            &game,
            "data.pbo",
            "dz\\data",
            &[
                ("wall_co.paa", &paa(RED)),
                ("red_co.paa", &paa(RED)),
                ("green_co.paa", &paa(GREEN)),
                ("blue_co.paa", &paa(BLUE)),
                ("crate.p3d", &model("dz\\data\\blue_co.paa", None)),
            ],
        );
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let pictures = tmp.path().join("pictures");
        Install {
            tmp,
            game,
            pictures,
        }
    }

    fn load(&self) -> Loaded {
        self.load_mods(&[])
    }

    fn load_mods(&self, mods: &[&str]) -> Loaded {
        let cache = CacheOptions::new(self.tmp.path().join("cache"), "test");
        let options = LoadOptions::new(cache, Branch::Stable, "test build");
        let mods: Vec<ModSource> = mods
            .iter()
            .map(|name| {
                let spec = ModSpec::Dir(self.tmp.path().join(name));
                resolve_mod(&spec, Branch::Stable, &[]).unwrap()
            })
            .collect();
        load(&self.game, &mods, &options, &mut Warnings::new()).unwrap()
    }

    fn options(&self) -> PictureOptions {
        PictureOptions::new(self.pictures.clone(), "test")
    }

    /// Gives every list a time of the past, so that a list that is written again shows.
    fn age_lists(&self) {
        for list in self.files("json") {
            set_time(&list, old());
        }
    }

    /// The number of lists that were written since [`Install::age_lists`].
    fn written(&self) -> usize {
        self.files("json")
            .iter()
            .filter(|list| fs::metadata(list).unwrap().modified().unwrap() != old())
            .count()
    }

    fn files(&self, extension: &str) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(&self.pictures)
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().path())
                    .filter(|path| path.extension().is_some_and(|e| e == extension))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        files
    }
}

fn old() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

fn set_time(path: &Path, time: SystemTime) {
    File::options()
        .append(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

const WALL: &str = "dz\\walls\\wall.p3d";
const SKIN: &str = "dz\\walls\\skin.p3d";
const OTHER: &str = "dz\\other\\other.p3d";

type Run = (BTreeMap<String, ModelRecord>, Vec<Warning>);

/// One thread: with more, two models that share a picture can write it one after the other. The list of the first
/// then has the time of the first file, and the next run writes this list again with the new time.
fn try_run(loaded: &Loaded, models: &[&str], options: PictureOptions) -> Result<Run, Error> {
    let models: Vec<String> = models.iter().map(ToString::to_string).collect();
    let mut records = BTreeMap::new();
    let mut warnings = Warnings::new();
    sheet(
        loaded,
        &models,
        &SheetOptions::default()
            .with_threads(1)
            .with_pictures(options),
        &mut |record| {
            records.insert(record.model.clone(), record);
            Ok(())
        },
        &mut warnings,
    )?;
    Ok((records, warnings.into_warnings()))
}

fn run(loaded: &Loaded, models: &[&str], options: PictureOptions) -> Run {
    try_run(loaded, models, options).unwrap()
}

/// The columns of the pixels of the picture `shot` where this channel of RGB is the strong one.
fn columns(record: &ModelRecord, shot: &str, channel: usize) -> Vec<u32> {
    let picture = record.pictures.iter().find(|p| p.shot == shot).unwrap();
    let image = image::open(&picture.file).unwrap().to_rgb8();
    image
        .enumerate_pixels()
        .filter(|(_, _, pixel)| (0..3).all(|c| c == channel || pixel.0[c] < pixel.0[channel] / 2))
        .map(|(x, _, _)| x)
        .collect()
}

/// Whether a visible part of the front picture has this channel.
fn shows(record: &ModelRecord, channel: usize) -> bool {
    columns(record, "front", channel).len() > 500
}

#[test]
fn a_record_has_six_lossless_webp_pictures_of_400_pixels() {
    let install = Install::new();
    let (records, _) = run(&install.load(), &[WALL], install.options());
    let record = &records[WALL];
    assert_eq!(record.problems, Vec::<String>::new());
    assert_eq!(record.picture_state, PictureState::Drawn);
    // the model has no Geometry LOD, so that is why there is no plan
    assert!(record.plan.is_none() && record.no_collision_mesh);
    let names: Vec<_> = record.pictures.iter().map(|p| p.shot).collect();
    assert_eq!(
        names,
        ["front", "right", "back", "left", "angled", "angled_back"]
    );
    assert_eq!(names, Shot::SIX.map(|shot| shot.name));
    for picture in &record.pictures {
        let bytes = fs::read(&picture.file).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..16], b"WEBPVP8L");
        assert_eq!(picture.sha1.len(), 40);
        let name = format!("{}.webp", picture.sha1);
        assert_eq!(picture.file, install.pictures.join(name));
        let image = image::load_from_memory(&bytes).unwrap();
        assert_eq!((image.width(), image.height()), (400, 400));
    }
    for list in install.files("json") {
        let text = fs::read_to_string(list).unwrap();
        assert!(
            !text.contains(install.tmp.path().to_str().unwrap()),
            "{text}"
        );
    }
}

#[test]
fn a_second_run_draws_nothing() {
    let install = Install::new();
    let loaded = install.load();
    let models = [WALL, SKIN, OTHER];
    let first = run(&loaded, &models, install.options());
    assert!(
        first
            .1
            .iter()
            .any(|w| w.name == Some("render-missing-texture")),
        "{:?}",
        first.1
    );
    install.age_lists();
    let second = run(&loaded, &models, install.options());
    assert_eq!(install.written(), 0);
    // the records and the warnings are those of the drawing
    assert_eq!(second, first);
    run(&loaded, &models, install.options().with_refresh(true));
    assert_eq!(install.written(), 3);
}

#[test]
fn without_draw_only_stored_pictures_are_given() {
    let install = Install::new();
    let loaded = install.load();
    let (records, warnings) = run(&loaded, &[WALL], install.options().with_draw(false));
    assert_eq!(records[WALL].pictures, []);
    assert!(records[WALL].problems.is_empty() && warnings.is_empty());
    assert_eq!(records[WALL].picture_state, PictureState::Waiting);
    assert!(!install.pictures.exists());
    let drawn = run(&loaded, &[WALL], install.options());
    let stored = run(&loaded, &[WALL, SKIN], install.options().with_draw(false));
    assert_eq!(stored.0[WALL], drawn.0[WALL]);
    assert_eq!(stored.0[SKIN].pictures, []);
    assert_eq!(stored.0[SKIN].picture_state, PictureState::Waiting);
    assert_eq!(stored.0[WALL].picture_state, PictureState::Drawn);
}

#[test]
fn a_changed_pbo_draws_only_its_models() {
    let install = Install::new();
    let loaded = install.load();
    let models = [WALL, SKIN, OTHER];
    run(&loaded, &models, install.options());
    install.age_lists();
    set_time(&install.game.join("addons/other.pbo"), old());
    run(&install.load(), &models, install.options());
    assert_eq!(install.written(), 1);
}

#[test]
fn other_options_or_another_version_draw_again() {
    let install = Install::new();
    let loaded = install.load();
    run(&loaded, &[WALL], install.options());
    let mut other = install.options();
    other.tool_version = "test 2".to_string();
    install.age_lists();
    run(&loaded, &[WALL], other);
    assert_eq!(install.written(), 1);
    // only the size differs from the stored pictures
    run(&loaded, &[WALL], install.options());
    let mut small = install.options();
    small.render.width = 200;
    small.render.height = 200;
    install.age_lists();
    let (records, _) = run(&loaded, &[WALL], small);
    assert_eq!(install.written(), 1);
    for picture in &records[WALL].pictures {
        let image = image::open(&picture.file).unwrap();
        assert_eq!((image.width(), image.height()), (200, 200));
    }
    let (records, _) = run(
        &loaded,
        &[WALL],
        install.options().with_shots(vec![Shot::SIX[4]]),
    );
    assert_eq!(records[WALL].pictures.len(), 1);
}

#[test]
fn a_texture_that_appears_draws_its_model_again() {
    let install = Install::new();
    let loaded = install.load();
    let first = run(&loaded, &[OTHER], install.options()).0;
    assert!(!shows(&first[OTHER], 1));
    write_pbo(
        &install.game,
        "late.pbo",
        "dz\\late",
        &[("late_co.paa", &paa(GREEN))],
    );
    let (second, warnings) = run(&install.load(), &[OTHER], install.options());
    assert!(shows(&second[OTHER], 1));
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_mod_that_replaces_a_texture_draws_again() {
    let install = Install::new();
    let models = [SKIN, WALL];
    let first = run(&install.load(), &models, install.options()).0;
    assert!(shows(&first[WALL], 0));
    write_pbo(
        &install.tmp.path().join("@paint"),
        "paint.pbo",
        "dz\\data",
        &[
            ("wall_co.paa", &paa(BLUE)),
            ("green_co.paa", &paa(GREEN)),
            ("blue_co.paa", &paa(BLUE)),
            ("crate.p3d", &model("dz\\data\\blue_co.paa", None)),
        ],
    );
    install.age_lists();
    let second = run(&install.load_mods(&["@paint"]), &models, install.options()).0;
    assert!(!shows(&second[WALL], 0) && shows(&second[WALL], 2));
}

#[test]
fn a_proxy_that_becomes_a_slot_is_not_drawn_any_more() {
    let install = Install::new();
    let first = run(&install.load(), &[WALL, SKIN], install.options()).0;
    write_pbo(
        &install.tmp.path().join("@slot"),
        "slot.pbo",
        "slot",
        &[(
            "config.cpp",
            br#"class CfgNonAIVehicles {
                class Proxycrate { model = "\dz\data\crate.p3d"; inventorySlot = "crate"; };
            };"#,
        )],
    );
    install.age_lists();
    let loaded = install.load_mods(&["@slot"]);
    let second = run(&loaded, &[WALL, SKIN], install.options()).0;
    assert_eq!(install.written(), 1);
    assert_ne!(second[WALL].pictures, first[WALL].pictures);
    // and back again
    install.age_lists();
    let third = run(&install.load(), &[WALL, SKIN], install.options()).0;
    assert_eq!(install.written(), 1);
    assert_eq!(third[WALL].pictures, first[WALL].pictures);
}

#[test]
fn a_damaged_list_or_picture_is_drawn_again() {
    let install = Install::new();
    let loaded = install.load();
    let first = run(&loaded, &[WALL], install.options()).0;
    let file = first[WALL].pictures[0].file.clone();
    let good = fs::read(&file).unwrap();
    let list = install.files("json").remove(0);
    let damages: [&dyn Fn(); 5] = [
        &|| fs::write(&list, b"{ not a list").unwrap(),
        &|| fs::write(&list, vec![b' '; 8 << 20]).unwrap(),
        &|| fs::write(&file, &good[..good.len() / 2]).unwrap(),
        &|| fs::write(&file, vec![0; good.len()]).unwrap(),
        &|| fs::remove_file(&file).unwrap(),
    ];
    for (number, damage) in damages.iter().enumerate() {
        damage();
        let again = run(&loaded, &[WALL], install.options()).0;
        assert_eq!(again, first, "damage {number}");
        assert_eq!(fs::read(&file).unwrap(), good, "damage {number}");
        assert!(
            fs::read(&list).unwrap().starts_with(b"{\""),
            "damage {number}"
        );
    }
    // another time and the same bytes: nothing is drawn, and the list takes the new time, so that the next run
    // does not read the picture again
    set_time(&file, old());
    install.age_lists();
    assert_eq!(run(&loaded, &[WALL], install.options()).0, first);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), old());
    assert_eq!(install.written(), 1);
    install.age_lists();
    assert_eq!(run(&loaded, &[WALL], install.options()).0, first);
    assert_eq!(install.written(), 0);
}

#[test]
fn textures_come_from_the_first_placeable_class() {
    let install = Install::new();
    let (records, _) = run(&install.load(), &[SKIN], install.options());
    assert!(shows(&records[SKIN], 1) && !shows(&records[SKIN], 2));
}

#[test]
fn the_first_class_is_by_its_class_path() {
    let install = Install::new();
    write_pbo(
        &install.tmp.path().join("@order"),
        "order.pbo",
        "order",
        &[(
            "config.cpp",
            br#"class CfgNonAIVehicles {
                class Zulu {
                    scope = 2;
                    model = "\dz\walls\skin.p3d";
                    hiddenSelections[] = {"camo"};
                    hiddenSelectionsTextures[] = {"dz\data\blue_co.paa"};
                };
            };"#,
        )],
    );
    let loaded = install.load_mods(&["@order"]);
    let (records, _) = run(&loaded, &[SKIN], install.options());
    assert_eq!(records[SKIN].classes[0].class, "CfgNonAIVehicles/Zulu");
    assert!(shows(&records[SKIN], 2) && !shows(&records[SKIN], 1));
}

fn mean(columns: &[u32]) -> u32 {
    let count = u32::try_from(columns.len()).unwrap();
    columns.iter().sum::<u32>() / count
}

#[test]
fn all_parts_and_the_axes_of_the_file() {
    let install = Install::new();
    let (records, _) = run(&install.load(), &[SKIN], install.options());
    // `Land_Skin_B` is turned in the game; in the axes of the file the small face (red) is right of the large one
    let (small, large) = (
        columns(&records[SKIN], "front", 0),
        columns(&records[SKIN], "front", 1),
    );
    assert!(mean(&small) > mean(&large));
}

#[test]
fn a_model_that_cannot_be_drawn_has_a_problem_without_a_local_path() {
    let install = Install::new();
    // a model without a visual LOD
    let mut p3d = P3D::new(257);
    p3d.lods.push(LOD::new(1.0e13));
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    write_pbo(&install.game, "bad.pbo", "dz\\bad", &[("bad.p3d", &bytes)]);
    let loaded = install.load();
    let bad = "dz\\bad\\bad.p3d";
    let first = run(&loaded, &[bad], install.options());
    let record = &first.0[bad];
    assert_eq!(record.pictures, []);
    let problem = record.problems.last().unwrap();
    assert!(problem.starts_with("no pictures: "), "{problem}");
    assert!(!problem.contains(install.tmp.path().to_str().unwrap()));
    assert_eq!(record.picture_state, PictureState::Failed);
    // the failure is stored too
    install.age_lists();
    assert_eq!(run(&loaded, &[bad], install.options()), first);
    assert_eq!(
        run(&loaded, &[bad], install.options().with_draw(false)).0,
        first.0
    );
    assert_eq!(install.written(), 0);
}

#[test]
fn unusable_options_or_a_folder_that_cannot_be_made_end_the_run() {
    let install = Install::new();
    let loaded = install.load();
    let mut tiny = install.options();
    tiny.render.width = 1;
    assert!(try_run(&loaded, &[WALL], tiny).is_err());
    let file = install.tmp.path().join("a file");
    fs::write(&file, b"x").unwrap();
    let mut blocked = install.options();
    blocked.dir = file.join("pictures");
    assert!(try_run(&loaded, &[WALL], blocked).is_err());
}

#[test]
fn one_and_four_threads_give_the_same_pictures() {
    let install = Install::new();
    let loaded = install.load();
    let models = [WALL.to_string(), SKIN.to_string(), OTHER.to_string()];
    let [one, four] = [1, 4].map(|threads| {
        let mut options = install.options();
        options.dir = install.tmp.path().join(format!("pictures {threads}"));
        let mut names = Vec::new();
        sheet(
            &loaded,
            &models,
            &SheetOptions::default()
                .with_threads(threads)
                .with_pictures(options),
            &mut |record| {
                names.extend(record.pictures.into_iter().map(|picture| picture.sha1));
                Ok(())
            },
            &mut Warnings::new(),
        )
        .unwrap();
        names
    });
    assert_eq!(one.len(), 18);
    assert_eq!(one, four);
}

fn models(list: &[&str]) -> UnusedOptions {
    UnusedOptions::new(list.iter().map(ToString::to_string).collect())
}

fn age_pictures(install: &Install) {
    for picture in install.files("webp") {
        set_time(&picture, old());
    }
}

#[test]
fn unused_pictures_and_only_those_are_removed() {
    let install = Install::new();
    let gone = remove_unused_pictures(&install.pictures, &models(&[])).unwrap();
    assert_eq!(gone, 0);
    let loaded = install.load();
    let (records, _) = run(&loaded, &[WALL, SKIN], install.options());
    let used = install.files("webp");
    let lists = install.files("json");
    let orphan = install.pictures.join(format!("{}.webp", "a".repeat(40)));
    let young = install.pictures.join(format!("{}.webp", "b".repeat(40)));
    let temporary = install
        .pictures
        .join(format!(".{}.webp.1.2.tmp", "c".repeat(40)));
    let foreign = install.pictures.join("holiday.webp");
    let notes = install.pictures.join("notes.json");
    let other_notes = install.pictures.join(format!("{}.json", "d".repeat(40)));
    for file in [&orphan, &young, &temporary, &foreign, &notes, &other_notes] {
        fs::write(file, b"{}").unwrap();
    }
    age_pictures(&install);
    for file in [&temporary, &notes, &other_notes] {
        set_time(file, old());
    }
    set_time(&young, SystemTime::now());
    let gone = remove_unused_pictures(&install.pictures, &models(&[WALL, SKIN])).unwrap();
    assert_eq!(gone, 2);
    assert!(!orphan.exists() && !temporary.exists());
    assert!(
        [&young, &foreign, &notes, &other_notes]
            .iter()
            .all(|f| f.exists())
    );
    assert!(used.iter().chain(&lists).all(|file| file.exists()));
    assert!(records[WALL].pictures.iter().all(|p| p.file.exists()));
}

#[test]
fn the_lists_of_other_models_go_and_kept_pictures_stay() {
    let install = Install::new();
    let loaded = install.load();
    let (records, _) = run(&loaded, &[WALL, SKIN], install.options());
    age_pictures(&install);
    let kept = &records[SKIN].pictures[0];
    let options = models(&["DZ\\Walls\\Wall.p3d"]).with_keep([kept.sha1.clone()]);
    assert!(remove_unused_pictures(&install.pictures, &options).unwrap() > 1);
    assert_eq!(install.files("json").len(), 1);
    assert!(kept.file.exists());
    assert!(records[WALL].pictures.iter().all(|p| p.file.exists()));
    assert!(!records[SKIN].pictures[4].file.exists());
}

#[test]
fn a_picture_that_is_used_again_is_young_again() {
    let install = Install::new();
    let loaded = install.load();
    run(&loaded, &[WALL], install.options());
    for list in install.files("json") {
        fs::remove_file(list).unwrap();
    }
    age_pictures(&install);
    let (records, _) = run(&loaded, &[WALL], install.options());
    for picture in &records[WALL].pictures {
        let age = fs::metadata(&picture.file)
            .unwrap()
            .modified()
            .unwrap()
            .elapsed();
        assert!(age.unwrap() < Duration::from_secs(300), "{}", picture.shot);
    }
    // the list has the new times
    install.age_lists();
    run(&loaded, &[WALL], install.options());
    assert_eq!(install.written(), 0);
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_picture_is_drawn_again() {
    let install = Install::new();
    let loaded = install.load();
    let (records, _) = run(&loaded, &[WALL], install.options());
    let file = &records[WALL].pictures[0].file;
    let good = fs::read(file).unwrap();
    let other = install.tmp.path().join("other");
    fs::write(&other, vec![0; good.len()]).unwrap();
    fs::remove_file(file).unwrap();
    std::os::unix::fs::symlink(&other, file).unwrap();
    run(&loaded, &[WALL], install.options());
    assert!(fs::symlink_metadata(file).unwrap().is_file());
    assert_eq!(fs::read(file).unwrap(), good);
}

#[test]
fn the_list_of_another_model_is_not_taken() {
    let install = Install::new();
    let loaded = install.load();
    run(&loaded, &[OTHER], install.options());
    let of_other = install.files("json").remove(0);
    let other = run(&loaded, &[OTHER], install.options()).0;
    run(&loaded, &[WALL], install.options());
    let of_wall = install
        .files("json")
        .into_iter()
        .find(|list| *list != of_other)
        .unwrap();
    fs::copy(of_wall, &of_other).unwrap();
    assert_eq!(run(&loaded, &[OTHER], install.options()).0, other);
}

#[test]
fn a_pbo_that_is_gone_while_drawing_gives_no_picture() {
    let install = Install::new();
    let loaded = install.load();
    let data = install.game.join("addons/data.pbo");
    let away = install.tmp.path().join("data.pbo");
    fs::rename(&data, &away).unwrap();
    let (records, _) = run(&loaded, &[WALL], install.options());
    let record = &records[WALL];
    assert_eq!(record.pictures, []);
    assert_eq!(
        record.problems,
        ["no pictures: a file of the model could not be read or changed while it was drawn"]
    );
    assert_eq!(install.files("json"), Vec::<PathBuf>::new());
    fs::rename(&away, &data).unwrap();
    let (records, warnings) = run(&loaded, &[WALL], install.options());
    assert!(shows(&records[WALL], 0));
    assert!(records[WALL].problems.is_empty(), "{:?}", records[WALL]);
    assert!(
        warnings
            .iter()
            .all(|w| w.name != Some("render-missing-texture"))
    );
}

#[test]
fn a_file_that_is_damaged_is_drawn_once_and_its_list_has_no_local_path() {
    let install = Install::new();
    let loaded = install.load();
    // the data of the last entry, a texture, is cut
    let data = install.game.join("addons/data.pbo");
    let bytes = fs::read(&data).unwrap();
    fs::write(&data, &bytes[..bytes.len() - 100]).unwrap();
    let first = run(&loaded, &[WALL], install.options());
    assert_eq!(first.0[WALL].pictures.len(), 6, "{first:?}");
    assert!(
        first
            .1
            .iter()
            .any(|w| w.name == Some("render-missing-texture")),
        "{first:?}"
    );
    let local = install.tmp.path().to_str().unwrap();
    for list in install.files("json") {
        let text = fs::read_to_string(list).unwrap();
        assert!(text.contains("\"failed\":true"), "{text}");
        assert!(!text.contains(local), "{text}");
    }
    install.age_lists();
    let second = run(&loaded, &[WALL], install.options());
    assert_eq!(second.0, first.0);
    assert_eq!(install.written(), 0);
}

#[test]
fn a_list_that_would_be_too_long_is_a_stored_failure() {
    let install = Install::new();
    let mut lod = LOD::new(1.0);
    lod.face_normals.push((0.0, 0.0, -1.0));
    for number in 0..4095 {
        let texture = format!("dz\\many\\{number:0>1010}.paa");
        add_face(
            &mut lod,
            &[[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [2.0, 0.0, 0.0]],
            &texture,
        );
    }
    let mut p3d = P3D::new(257);
    p3d.lods.push(lod);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    write_pbo(
        &install.game,
        "many.pbo",
        "dz\\many",
        &[("many.p3d", &bytes)],
    );
    let loaded = install.load();
    let many = "dz\\many\\many.p3d";
    let first = run(&loaded, &[many], install.options()).0;
    assert_eq!(first[many].pictures, []);
    assert_eq!(
        first[many].problems.last().unwrap(),
        "no pictures: the drawing asks for too many files to list them"
    );
    install.age_lists();
    assert_eq!(run(&loaded, &[many], install.options()).0, first);
    assert_eq!(install.written(), 0);
}

/// Two faces in planes of constant x: red at x = -1 m, green at x = 1 m.
fn sides() -> Vec<u8> {
    let mut lod = LOD::new(1.0);
    lod.face_normals.push((0.0, 0.0, -1.0));
    for (x, texture) in [
        (-1.0, "dz\\data\\red_co.paa"),
        (1.0, "dz\\data\\green_co.paa"),
    ] {
        add_face(
            &mut lod,
            &[[x, 0.0, -1.0], [x, 2.0, -1.0], [x, 2.0, 1.0], [x, 0.0, 1.0]],
            texture,
        );
    }
    let mut p3d = P3D::new(257);
    p3d.lods.push(lod);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    bytes
}

#[test]
fn right_shows_the_side_at_minus_x_and_left_that_at_plus_x() {
    let install = Install::new();
    write_pbo(
        &install.game,
        "sides.pbo",
        "dz\\sides",
        &[("sides.p3d", &sides())],
    );
    let model = "dz\\sides\\sides.p3d";
    let (records, _) = run(&install.load(), &[model], install.options());
    let record = &records[model];
    let seen = |shot, channel| columns(record, shot, channel).len() > 500;
    assert!(seen("right", 0) && !seen("right", 1));
    assert!(seen("left", 1) && !seen("left", 0));
}

/// 30 models use the texture PBO. After the first record it cannot be read; later it is back with its old time.
#[test]
fn a_pbo_that_cannot_be_read_for_a_while_leaves_no_wrong_picture() {
    for way in ["a folder in its place", "renamed away", "no permission"] {
        if way == "no permission" && cfg!(not(unix)) {
            continue;
        }
        let install = Install::new();
        let names: Vec<String> = (0..30).map(|n| format!("m{n:02}.p3d")).collect();
        let bytes = model("dz\\data\\wall_co.paa", None);
        let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &bytes[..])).collect();
        write_pbo(&install.game, "thirty.pbo", "dz\\thirty", &entries);
        let loaded = install.load();
        let models: Vec<String> = names.iter().map(|n| format!("dz\\thirty\\{n}")).collect();
        let data = install.game.join("addons/data.pbo");
        let away = install.tmp.path().join("data.pbo");
        let options = SheetOptions::default()
            .with_threads(1)
            .with_pictures(install.options());
        let mut records = Vec::new();
        sheet(
            &loaded,
            &models,
            &options,
            &mut |record| {
                if records.is_empty() {
                    match way {
                        "no permission" => set_mode(&data, 0),
                        _ => fs::rename(&data, &away).unwrap(),
                    }
                    if way == "a folder in its place" {
                        fs::create_dir(&data).unwrap();
                    }
                }
                records.push(record);
                Ok(())
            },
            &mut Warnings::new(),
        )
        .unwrap();
        let readable_as_root = way == "no permission" && File::open(&data).is_ok();
        match way {
            "no permission" => set_mode(&data, 0o644),
            "renamed away" => fs::rename(&away, &data).unwrap(),
            _ => {
                fs::remove_dir(&data).unwrap();
                fs::rename(&away, &data).unwrap();
            }
        }
        let mut without = 0;
        for record in &records {
            if record.pictures.is_empty() {
                without += 1;
                assert_eq!(
                    record.problems,
                    [
                        "no pictures: a file of the model could not be read or changed while it was drawn"
                    ],
                    "{way}: {}",
                    record.model
                );
            } else {
                assert!(shows(record, 0), "{way}: {}", record.model);
            }
        }
        assert!(without > 20 || readable_as_root, "{way}: {without}");
        let list: Vec<&str> = models.iter().map(String::as_str).collect();
        let (again, _) = run(&loaded, &list, install.options());
        for record in again.values() {
            assert!(record.problems.is_empty(), "{way}: {record:?}");
            assert!(shows(record, 0), "{way}: {}", record.model);
        }
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[test]
fn a_model_that_needs_too_much_work_has_no_pictures() {
    let install = Install::new();
    let loaded = install.load();
    let options = || PictureOptions::new(install.pictures.clone(), "1");
    let none = |record: &ModelRecord| {
        assert_eq!(record.picture_state, PictureState::Failed);
        assert_eq!(record.pictures, []);
        assert!(
            record.problems.iter().any(|p| p.contains("too much work")),
            "{:?}",
            record.problems
        );
    };
    let cut = run(&loaded, &[WALL], options().with_max_work(1));
    none(&cut.0[WALL]);
    // the failure is stored, and another limit draws again
    none(&run(&loaded, &[WALL], options().with_max_work(1)).0[WALL]);
    let drawn = run(&loaded, &[WALL], options());
    assert_eq!(drawn.0[WALL].pictures.len(), 6);
    // each picture of this model alone is below the limit: it is for all six together
    let one = options()
        .with_shots(vec![Shot::SIX[0]])
        .with_max_work(200_000);
    assert_eq!(run(&loaded, &[WALL], one).0[WALL].pictures.len(), 1);
    none(&run(&loaded, &[WALL], options().with_max_work(200_000)).0[WALL]);
    // the limit is for pictures of 400 pixels square and grows with larger ones
    let large = options()
        .with_shots(vec![Shot::SIX[0]])
        .with_render(RenderOptions::new(800, 800, None))
        .with_max_work(200_000);
    assert_eq!(run(&loaded, &[WALL], large).0[WALL].pictures.len(), 1);
}

/// One run of `models` with `threads` threads: the records and the warnings.
fn run_threads(loaded: &Loaded, models: &[&str], options: PictureOptions, threads: usize) -> Run {
    let models: Vec<String> = models.iter().map(ToString::to_string).collect();
    let mut records = BTreeMap::new();
    let mut warnings = Warnings::new();
    sheet(
        loaded,
        &models,
        &SheetOptions::default()
            .with_threads(threads)
            .with_pictures(options),
        &mut |record| {
            records.insert(record.model.clone(), record);
            Ok(())
        },
        &mut warnings,
    )
    .unwrap();
    (records, warnings.into_warnings())
}

/// An MLOD model without a triangle that has one proxy at x = 3 m for each of `proxies`: only the reading of the
/// proxy models costs work.
fn proxy_only(proxies: &[&str]) -> Vec<u8> {
    let mut lod = LOD::new(1.0);
    for proxy in proxies {
        let placement = ProxyPlacement::at([3.0, 0.0, 0.0]).with_size(1.0);
        lod.add_proxy(&format!("\\{proxy}"), 1, &placement).unwrap();
    }
    let mut p3d = P3D::new(257);
    p3d.lods.push(lod);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    bytes
}

/// An MLOD model of `count` points at one place without a face, with one proxy at x = 3 m for each of `proxies`:
/// its bytes are what the reading of it costs, and no triangle draws work.
fn wide(count: usize, proxies: &[&str]) -> Vec<u8> {
    let mut lod = LOD::new(1.0);
    for _ in 0..count {
        lod.points.push(Point::new());
    }
    for proxy in proxies {
        let placement = ProxyPlacement::at([3.0, 0.0, 0.0]).with_size(1.0);
        lod.add_proxy(&format!("\\{proxy}"), 1, &placement).unwrap();
    }
    let mut p3d = P3D::new(257);
    p3d.lods.push(lod);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    bytes
}

/// [`model`] with one proxy more at x = 3 m for each of `proxies`.
fn with_proxies(bytes: &[u8], proxies: &[&str]) -> Vec<u8> {
    let mut p3d = P3D::read(&mut Cursor::new(bytes)).unwrap();
    let lod = &mut p3d.lods[0];
    for proxy in proxies {
        let placement = ProxyPlacement::at([3.0, 0.0, 0.0]).with_size(1.0);
        lod.add_proxy(&format!("\\{proxy}"), 1, &placement).unwrap();
    }
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    bytes
}

/// The JSON of the list of `model` in the folder `dir`: what a later run reads.
fn list_text(dir: &Path, model: &str) -> String {
    let needle = format!("\"model\":\"{}\"", model.replace('\\', "\\\\"));
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| fs::read_to_string(path).unwrap())
        .filter(|text| text.contains(&needle))
        .collect();
    assert_eq!(found.len(), 1, "the list of {model}");
    found.remove(0)
}

const ONE: &str = "dz\\game\\one.p3d";
const HEAVY_A: &str = "dz\\heavy\\a.p3d";
const HEAVY_B: &str = "dz\\heavy\\b.p3d";
const HEAVY_C: &str = "dz\\extra\\c.p3d";

/// The work limit of the mod of the tests: more than one `.p3d` file of the proxy, and less than the four models
/// of the mod have together.
const TIGHT: u64 = 4_000;

/// The problem of a model that is over its part of the work limit of its mod.
const OVER: &str = "no pictures: the pictures of the model need too much work: more than its part of the work \
                    limit of its mod";

/// The problem of a model of the game that is over the work limit of a game model with proxy models of a mod.
const OVER_GAME: &str = "no pictures: the pictures of the model need too much work: more than the limit of a game \
                         model with proxy models of a mod";

impl Install {
    /// A game with only its config, and the folders of a test.
    fn empty() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        write_pbo(
            &game,
            "config.pbo",
            "dz\\cfg",
            &[("config.cpp", &b"class CfgVehicles {};"[..])],
        );
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let pictures = tmp.path().join("pictures");
        Install {
            tmp,
            game,
            pictures,
        }
    }

    /// The folder of the mod `@heavy`.
    fn mod_dir(&self) -> PathBuf {
        self.tmp.path().join("@heavy")
    }

    /// A game with one model `dz\game\one.p3d`, and a mod `@heavy` with the models `dz\heavy\a.p3d` and
    /// `dz\heavy\b.p3d`. The model of the game has the two proxies that the mod has, and the models of the mod
    /// share one of them. Each proxy has `points` points, so it costs about 12 bytes for a point to read, and no
    /// triangle draws work.
    fn of_shared_proxies(points: usize) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        write_pbo(
            &game,
            "config.pbo",
            "dz\\cfg",
            &[("config.cpp", &b"class CfgVehicles {};"[..])],
        );
        write_pbo(
            &game,
            "game.pbo",
            "dz\\game",
            &[(
                "one.p3d",
                &proxy_only(&["dz\\data\\part", "dz\\data\\part2"]),
            )],
        );
        let mod_dir = tmp.path().join("@heavy");
        write_pbo(
            &mod_dir,
            "heavy.pbo",
            "dz\\heavy",
            &[
                ("a.p3d", &proxy_only(&["dz\\data\\part"])),
                ("b.p3d", &proxy_only(&["dz\\data\\part"])),
            ],
        );
        let part = wide(points, &[]);
        write_pbo(
            &mod_dir,
            "parts.pbo",
            "dz\\data",
            &[("part.p3d", &part), ("part2.p3d", &part)],
        );
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let pictures = tmp.path().join("pictures");
        Install {
            tmp,
            game,
            pictures,
        }
    }

    /// A game with only its config, and a mod `@heavy` with the model `dz\heavy\a.p3d` of `points` points, which
    /// has the two proxies `dz\data\part.p3d` and `dz\data\part2.p3d`, and the model `dz\heavy\b.p3d`, which has
    /// `dz\data\part.p3d` as its proxy. Each proxy model has 500 points.
    fn of_a_heavy_model(points: usize) -> Self {
        let install = Self::empty();
        let mod_dir = install.mod_dir();
        write_pbo(
            &mod_dir,
            "heavy.pbo",
            "dz\\heavy",
            &[
                (
                    "a.p3d",
                    &wide(points, &["dz\\data\\part", "dz\\data\\part2"]),
                ),
                ("b.p3d", &proxy_only(&["dz\\data\\part"])),
            ],
        );
        let part = wide(500, &[]);
        write_pbo(
            &mod_dir,
            "parts.pbo",
            "dz\\data",
            &[("part.p3d", &part), ("part2.p3d", &part)],
        );
        install
    }

    /// A game with the texture `dz\data\red_co.paa`, and a mod `@heavy` with the model `dz\heavy\a.p3d`, a face of
    /// 2 m with the red texture and the proxy `dz\data\part.p3d` of `points` points.
    fn of_a_model_over_both_limits(points: usize) -> Self {
        let install = Self::empty();
        write_pbo(
            &install.game,
            "textures.pbo",
            "dz\\textures",
            &[("red_co.paa", &paa(RED))],
        );
        let mod_dir = install.mod_dir();
        write_pbo(
            &mod_dir,
            "heavy.pbo",
            "dz\\heavy",
            &[(
                "a.p3d",
                &with_proxies(
                    &model("dz\\textures\\red_co.paa", None),
                    &["dz\\data\\part"],
                ),
            )],
        );
        write_pbo(
            &mod_dir,
            "parts.pbo",
            "dz\\data",
            &[("part.p3d", &wide(points, &[]))],
        );
        install
    }

    /// A game with the texture `dz\data\red_co.paa`, and a mod `@heavy` with the model `dz\heavy\a.p3d` of
    /// `points` points, which has the proxy `dz\data\red.p3d`: a face of 2 m with the red texture.
    fn of_a_wide_model_with_a_red_proxy(points: usize) -> Self {
        let install = Self::empty();
        write_pbo(
            &install.game,
            "textures.pbo",
            "dz\\textures",
            &[("red_co.paa", &paa(RED))],
        );
        let mod_dir = install.mod_dir();
        write_pbo(
            &mod_dir,
            "heavy.pbo",
            "dz\\heavy",
            &[(
                "a.p3d",
                &with_points(
                    &with_points(&wide(points, &["dz\\data\\red"]), points),
                    points,
                ),
            )],
        );
        write_pbo(
            &mod_dir,
            "red.pbo",
            "dz\\data",
            &[("red.p3d", &model("dz\\textures\\red_co.paa", None))],
        );
        install
    }

    /// A game with the model `dz\game\one.p3d`, which has the proxies `dz\data\part.p3d`, a model of `points`
    /// points of the game, and `dz\broken\bad.p3d`, and a mod `@heavy` with the damaged `dz\broken\bad.p3d`.
    fn of_a_damaged_p3d_of_a_mod(points: usize) -> Self {
        let install = Self::empty();
        write_pbo(
            &install.game,
            "data.pbo",
            "dz\\data",
            &[("part.p3d", &wide(points, &[]))],
        );
        write_pbo(
            &install.game,
            "game.pbo",
            "dz\\game",
            &[(
                "one.p3d",
                &proxy_only(&["dz\\data\\part", "dz\\broken\\bad"]),
            )],
        );
        write_pbo(
            &install.mod_dir(),
            "broken.pbo",
            "dz\\broken",
            &[("bad.p3d", b"no model")],
        );
        install
    }
}

#[test]
fn the_p3d_files_of_a_mod_are_over_the_work_limit_of_its_models() {
    let install = Install::of_shared_proxies(500);
    // the proxy alone is over the part of each model of the mod
    assert!(wide(500, &[]).len() > usize::try_from(TIGHT).unwrap());
    let loaded = install.load_mods(&["@heavy"]);
    let (records, _) = run_threads(
        &loaded,
        &[HEAVY_A, HEAVY_B],
        install.options().with_max_mod_work(TIGHT),
        1,
    );
    for model in [HEAVY_A, HEAVY_B] {
        let record = &records[model];
        assert_eq!(record.pictures, [], "{model}");
        assert_eq!(record.picture_state, PictureState::Failed, "{model}");
        assert_eq!(record.problems.last().unwrap(), OVER, "{model}");
    }
}

#[test]
fn the_work_limit_of_a_mod_is_the_same_for_each_thread_count_and_selection() {
    let install = Install::of_shared_proxies(500);
    let loaded = install.load_mods(&["@heavy"]);
    let models = [HEAVY_A, HEAVY_B];
    let tight = || install.options().with_max_mod_work(TIGHT);
    let first = run_threads(&loaded, &models, tight(), 1);
    // another folder, so that the first run does not store its lists for this one
    let mut four = tight();
    four.dir = install.pictures.join("four threads");
    assert_eq!(run_threads(&loaded, &models, four, 4), first);
    // the part of a model is that of its mod, not that of the selection
    let mut alone = tight();
    alone.dir = install.pictures.join("one model");
    assert_eq!(
        run_threads(&loaded, &[HEAVY_A], alone, 1).0[HEAVY_A],
        first.0[HEAVY_A]
    );
    // half of the lists stored: the same records, and only the model without a list is drawn again
    install.age_lists();
    let lists = install.files("json");
    assert_eq!(lists.len(), 2);
    fs::remove_file(&lists[0]).unwrap();
    assert_eq!(run_threads(&loaded, &models, tight(), 4), first);
    assert_eq!(install.written(), 1);
}

#[test]
fn a_model_that_a_mod_gets_does_not_draw_its_siblings_again() {
    let install = Install::of_shared_proxies(500);
    let models = [HEAVY_A, HEAVY_B];
    let loaded = install.load_mods(&["@heavy"]);
    let first = run_threads(&loaded, &models, install.options(), 1);
    assert_eq!(first.0[HEAVY_A].pictures.len(), 6, "{:?}", first.0[HEAVY_A]);
    install.age_lists();
    // one model more in the mod: the part of each model is smaller, and no verdict changes
    write_pbo(
        &install.tmp.path().join("@heavy"),
        "more.pbo",
        "dz\\extra",
        &[("c.p3d", &proxy_only(&["dz\\data\\part"]))],
    );
    let loaded = install.load_mods(&["@heavy"]);
    let second = run_threads(&loaded, &[HEAVY_A, HEAVY_B, HEAVY_C], install.options(), 1);
    assert_eq!(
        second.0[HEAVY_C].pictures.len(),
        6,
        "{:?}",
        second.0[HEAVY_C]
    );
    assert_eq!(install.written(), 1);
    assert_eq!(second.0[HEAVY_A], first.0[HEAVY_A]);
    assert_eq!(second.0[HEAVY_B], first.0[HEAVY_B]);
}

#[test]
fn a_model_of_the_game_has_no_work_limit_of_a_mod() {
    let install = Install::of_shared_proxies(500);
    // the game has no proxy for the model, so only its own file counts
    let (records, _) = run_threads(
        &install.load(),
        &[ONE],
        install.options().with_max_mod_work(1),
        1,
    );
    assert_eq!(records[ONE].picture_state, PictureState::Drawn);
    assert_eq!(records[ONE].pictures.len(), 6);
    assert!(records[ONE].problems.is_empty(), "{:?}", records[ONE]);
    // a model of a mod with the same options has no pictures
    let mut heavy = install.options().with_max_mod_work(1);
    heavy.dir = install.pictures.join("one mod");
    let (records, _) = run_threads(&install.load_mods(&["@heavy"]), &[HEAVY_A], heavy, 1);
    assert_eq!(records[HEAVY_A].pictures, []);
}

#[test]
fn a_proxy_model_of_the_cache_does_not_change_the_list_of_a_model_over_its_part() {
    let install = Install::of_a_heavy_model(2_500);
    let loaded = install.load_mods(&["@heavy"]);
    // four models of the mod: the part of each is a quarter of 40 000
    let loose = || install.options().with_max_mod_work(40_000);
    // the cache of the run starts empty, and the model reads no `.p3d` file of it: its own bytes are over its part
    let (records, _) = run_threads(&loaded, &[HEAVY_A], loose(), 1);
    assert_eq!(records[HEAVY_A].problems.last().unwrap(), OVER);
    let empty = list_text(&install.pictures, HEAVY_A);
    // the other model of the mod reads the first proxy model before it, so that the cache has it. The drawing of
    // the model over its part must stop at the same place and count the same bytes.
    let mut shared = loose();
    shared.dir = install.pictures.join("shared proxies");
    let (records, _) = run_threads(&loaded, &[HEAVY_B, HEAVY_A], shared.clone(), 1);
    assert_eq!(records[HEAVY_B].picture_state, PictureState::Drawn);
    assert_eq!(records[HEAVY_A].problems.last().unwrap(), OVER);
    assert_eq!(list_text(&shared.dir, HEAVY_A), empty);
}

#[test]
fn a_model_over_both_limits_is_no_drawing_of_a_second_run() {
    let install = Install::of_a_model_over_both_limits(500);
    let loaded = install.load_mods(&["@heavy"]);
    let both = || install.options().with_max_work(1).with_max_mod_work(TIGHT);
    let (records, _) = run_threads(&loaded, &[HEAVY_A], both(), 1);
    // the part of its mod comes first: the limit of one model is over it too, and a list keeps the verdict of the
    // part, so that the next run finds it again
    assert_eq!(records[HEAVY_A].problems.last().unwrap(), OVER);
    install.age_lists();
    let (again, _) = run_threads(&loaded, &[HEAVY_A], both(), 1);
    assert_eq!(install.written(), 0);
    assert_eq!(again[HEAVY_A], records[HEAVY_A]);
}

#[test]
fn the_work_limit_of_a_mod_grows_with_the_pixels_of_the_pictures() {
    let install = Install::of_a_wide_model_with_a_red_proxy(65_535);
    let loaded = install.load_mods(&["@heavy"]);
    // two models of the mod: the part of each is 1 400 000 for pictures of 400 pixels and 5 600 000 for pictures of
    // 800, and the bytes of the model alone are between them
    let loose = || {
        install
            .options()
            .with_shots(vec![Shot::SIX[0]])
            .with_max_mod_work(2_800_000)
    };
    let (records, _) = run_threads(&loaded, &[HEAVY_A], loose(), 1);
    assert_eq!(records[HEAVY_A].problems.last().unwrap(), OVER);
    // larger pictures: the limit grows with their pixels, so the same bytes are below it
    let mut large = loose().with_render(RenderOptions::new(800, 800, None));
    large.dir = install.pictures.join("800 pixels");
    let (records, _) = run_threads(&loaded, &[HEAVY_A], large.clone(), 1);
    let record = &records[HEAVY_A];
    assert_eq!(record.problems, Vec::<String>::new());
    assert_eq!(record.pictures.len(), 1);
    // the proxy model is read and drawn: without it the picture shows no red
    assert!(shows(record, 0), "{:?}", record.problems);
    let text = list_text(&large.dir, HEAVY_A);
    assert!(!text.contains("\"failed\":true"), "{text}");
}

/// [`wide`] with a Geometry LOD of `count` points more: the file is larger, and no triangle draws work.
fn with_points(bytes: &[u8], count: usize) -> Vec<u8> {
    let mut p3d = P3D::read(&mut Cursor::new(bytes)).unwrap();
    let mut lod = LOD::new(1.0e13);
    for _ in 0..count {
        lod.points.push(Point::new());
    }
    p3d.lods.push(lod);
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    bytes
}

#[test]
fn a_p3d_file_of_a_mod_that_is_located_only_counts_for_a_model_of_the_game() {
    let install = Install::of_a_damaged_p3d_of_a_mod(25_000);
    let loaded = install.load_mods(&["@heavy"]);
    let options = || install.options().with_max_work(1_000_000);
    // the work of the model is over a quarter of the limit of one model, and it reads no `.p3d` file of a mod: the
    // damaged one is only located
    let (records, _) = run_threads(&loaded, &[ONE], options(), 1);
    assert_eq!(records[ONE].pictures, []);
    assert_eq!(records[ONE].problems.last().unwrap(), OVER_GAME);
    install.age_lists();
    let (again, _) = run_threads(&loaded, &[ONE], options(), 1);
    assert_eq!(install.written(), 0);
    assert_eq!(again[ONE], records[ONE]);
}

#[test]
fn a_model_of_the_game_keeps_the_limit_of_a_game_model_with_proxies_of_a_mod() {
    let install = Install::of_shared_proxies(500);
    let loaded = install.load_mods(&["@heavy"]);
    // the part of a model of this mod would leave this model of the game without pictures
    let (records, _) = run_threads(&loaded, &[ONE], install.options().with_max_mod_work(1), 1);
    assert_eq!(records[ONE].picture_state, PictureState::Drawn);
    assert_eq!(
        records[ONE].pictures.len(),
        6,
        "{:?}",
        records[ONE].problems
    );
    assert_eq!(records[ONE].problems, Vec::<String>::new());
}
