//! The features `index` and `render`: the selection of models and one record for each model.
#![cfg(all(feature = "index", feature = "render"))]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "tests; a failure is the point"
)]

#[path = "support/house.rs"]
mod house;
#[path = "support/house_mlod.rs"]
mod house_mlod;

use std::fs::{self, File};
use std::io::{Cursor, Error};
use std::path::{Path, PathBuf};

use dayzmake_core::building::{BuildingFilter, Category, Meshes};
use dayzmake_core::index::cache::CacheOptions;
use dayzmake_core::index::load::{LoadOptions, Loaded, load};
use dayzmake_core::index::mods::{ModSpec, resolve_mod};
use dayzmake_core::index::steam::Branch;
use dayzmake_core::measure::{Anchor, Placement, placement_height};
use dayzmake_core::odol::RESOLUTION_GEOMETRY;
use dayzmake_core::p3d::{P3D, Tagg};
use dayzmake_core::pbo::PBO;
use dayzmake_core::sheet::{ModelRecord, Selection, SheetOptions, select, sheet};
use dayzmake_core::warning::{Warning, Warnings};
use house::{Block, model, wall};
use tempfile::TempDir;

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

/// The bytes of an MLOD model of these meshes, with a visual LOD like the collision mesh and, when given, the
/// property `map` in the Geometry LOD.
fn p3d(meshes: &Meshes, map: Option<&str>) -> Vec<u8> {
    let mut model = P3D::read(&mut Cursor::new(house_mlod::mlod(meshes))).unwrap();
    let geometry = model
        .lods
        .iter_mut()
        .find(|lod| lod.resolution == RESOLUTION_GEOMETRY)
        .unwrap();
    if let Some(map) = map {
        let mut data = vec![0; 128];
        data[..3].copy_from_slice(b"map");
        data[64..64 + map.len()].copy_from_slice(map.as_bytes());
        geometry.taggs.push(Tagg::new(1, "#Property#", data));
    }
    let mut visual = geometry.clone();
    visual.resolution = 1.0;
    visual.taggs.clear();
    model.lods.push(visual);
    let mut bytes = Vec::new();
    model.write(&mut bytes).unwrap();
    bytes
}

fn block(x: f32, y: f32, z: f32) -> Vec<u8> {
    p3d(&model(&[Block([0.0; 3], [x, y, z])], &[], &[]), None)
}

/// A closed room of 6 m x 6 m: a building.
fn room() -> Meshes {
    model(
        &[
            wall(-3.0, -3.0, 3.0, -3.0),
            wall(-3.0, 3.0, 3.0, 3.0),
            wall(-3.0, -3.0, -3.0, 3.0),
            wall(3.0, -3.0, 3.0, 3.0),
        ],
        &[],
        &[],
    )
}

const GAME_CONFIG: &str = r#"
class CfgVehicles {
    class House { scope = 0; };
    class HouseNoDestruct : House {};
    class Land_House : HouseNoDestruct { scope = 2; model = "\dz\structures\house.p3d"; };
    class Land_House_Old : Land_House { scope = 0; };
    class Land_Hall : HouseNoDestruct { scope = 2; model = "\dz\structures\hall.p3d"; };
    class Land_Gone : HouseNoDestruct { scope = 2; model = "\dz\structures\gone.p3d"; };
};
"#;

const MOD_CONFIG: &str = r#"
class CfgVehicles {
    class House;
    class HouseNoDestruct : House {};
    class Land_Cabin : HouseNoDestruct { scope = 2; model = "\my\mod\cabin.p3d"; };
    class Land_Unplaced : HouseNoDestruct { scope = 0; model = "\my\mod\unplaced.p3d"; };
    class Land_Crate { scope = 2; model = "\my\mod\crate.p3d"; };
};
"#;

struct Install {
    tmp: TempDir,
    game: PathBuf,
}

impl Install {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        write_pbo(
            &game,
            "config.pbo",
            "dz\\cfg",
            &[("config.cpp", GAME_CONFIG.as_bytes())],
        );
        let house = p3d(&house::house(), None);
        let room = p3d(&room(), Some("church"));
        write_pbo(
            &game,
            "structures.pbo",
            "dz\\structures",
            &[
                ("house.p3d", &house),
                ("hall.p3d", &room),
                ("walls\\room.p3d", &room),
                ("tiny.p3d", &block(2.0, 3.0, 2.0)),
                ("flat.p3d", &block(5.0, 1.0, 5.0)),
                ("long.p3d", &block(160.0, 3.0, 4.0)),
                ("broken.p3d", b"MLOD and nothing"),
            ],
        );
        write_pbo(&game, "gear.pbo", "dz\\gear", &[("shed.p3d", &room)]);
        let mod_dir = tmp.path().join("@mod");
        write_pbo(
            &mod_dir,
            "mod.pbo",
            "my\\mod",
            &[
                ("config.cpp", MOD_CONFIG.as_bytes()),
                ("cabin.p3d", &room),
                ("unplaced.p3d", &room),
                ("crate.p3d", &room),
            ],
        );
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        Install { tmp, game }
    }

    fn load(&self) -> Loaded {
        let cache = CacheOptions::new(self.tmp.path().join("cache"), "test");
        let options = LoadOptions::new(cache, Branch::Stable, "test build");
        let m = resolve_mod(
            &ModSpec::Dir(self.tmp.path().join("@mod")),
            Branch::Stable,
            &[],
        )
        .unwrap();
        load(&self.game, &[m], &options, &mut Warnings::new()).unwrap()
    }
}

fn names(list: &[&str]) -> Selection {
    Selection::Names(list.iter().map(ToString::to_string).collect())
}

fn records(
    loaded: &Loaded,
    models: &[String],
    options: &SheetOptions,
) -> (Vec<ModelRecord>, Vec<Warning>) {
    let mut records = Vec::new();
    let mut warnings = Warnings::new();
    sheet(
        loaded,
        models,
        options,
        &mut |record| {
            records.push(record);
            Ok(())
        },
        &mut warnings,
    )
    .unwrap();
    (records, warnings.into_warnings())
}

fn one(loaded: &Loaded, name: &str) -> ModelRecord {
    let models = select(loaded, &names(&[name])).unwrap();
    let (mut list, _) = records(loaded, &models, &SheetOptions::default());
    assert_eq!(list.len(), 1, "{models:?}");
    list.remove(0)
}

fn buildings(loaded: &Loaded) -> Vec<String> {
    select(loaded, &Selection::Buildings(BuildingFilter::default())).unwrap()
}

#[test]
fn the_default_selection_is_the_buildings() {
    let install = Install::new();
    let loaded = install.load();
    // the broken and the missing model are candidates that cannot be read: their records say why
    assert_eq!(
        buildings(&loaded),
        [
            r"dz\structures\broken.p3d",
            r"dz\structures\hall.p3d",
            r"dz\structures\house.p3d",
            r"my\mod\cabin.p3d",
        ]
    );
    let all = select(&loaded, &Selection::All).unwrap();
    assert!(all.contains(&r"dz\gear\shed.p3d".to_string()));
    assert!(all.contains(&r"dz\structures\walls\room.p3d".to_string()));
    let mut sorted = all.clone();
    sorted.sort_by_key(|model| model.to_lowercase());
    sorted.dedup();
    assert_eq!(all, sorted);
}

#[test]
fn a_small_or_flat_model_is_no_building() {
    let install = Install::new();
    let loaded = install.load();
    let selected = buildings(&loaded);
    for name in ["tiny", "flat", "long"] {
        let path = format!(r"dz\structures\{name}.p3d");
        assert!(!selected.contains(&path), "{name}");
        // by name it is selected
        assert_eq!(select(&loaded, &names(&[&path])).unwrap(), [path]);
    }
    assert!(one(&loaded, r"dz\structures\tiny.p3d").building.is_none());
    assert!(one(&loaded, r"dz\structures\long.p3d").building.is_some());
}

#[test]
fn a_mod_model_needs_a_placeable_house_class() {
    let install = Install::new();
    let loaded = install.load();
    let selected = buildings(&loaded);
    assert!(selected.contains(&r"my\mod\cabin.p3d".to_string()));
    assert!(!selected.contains(&r"my\mod\unplaced.p3d".to_string()));
    assert!(!selected.contains(&r"my\mod\crate.p3d".to_string()));
}

#[test]
fn a_name_is_a_class_then_a_path_then_a_regex() {
    let install = Install::new();
    let loaded = install.load();
    let house = [r"dz\structures\house.p3d".to_string()];
    for name in ["land_house", "dz/structures/house", r"structures\\HOUSE\.p"] {
        assert_eq!(select(&loaded, &names(&[name])).unwrap(), house, "{name}");
    }
    // each model once, sorted
    let both = names(&[r"structures\\h", "Land_House"]);
    assert_eq!(
        select(&loaded, &both).unwrap(),
        [r"dz\structures\hall.p3d", r"dz\structures\house.p3d"]
    );
}

#[test]
fn a_name_without_a_match_is_an_error_that_names_it() {
    let install = Install::new();
    let loaded = install.load();
    for name in ["no_such_thing", "a(b", ""] {
        let error = select(&loaded, &names(&["Land_House", name])).unwrap_err();
        assert!(
            error.to_string().contains(&format!("\"{name}\"")),
            "{error}"
        );
    }
}

#[test]
fn a_record_has_the_measurements_the_classes_and_the_plan() {
    let install = Install::new();
    let loaded = install.load();
    let record = one(&loaded, "Land_House");
    assert_eq!(record.model, r"dz\structures\house.p3d");
    assert_eq!(record.source, "vanilla");
    let classes: Vec<_> = record
        .classes
        .iter()
        .map(|c| (c.class.as_str(), c.placeable, c.reversed))
        .collect();
    assert_eq!(
        classes,
        [
            ("CfgVehicles/Land_House", true, false),
            ("CfgVehicles/Land_House_Old", false, false)
        ]
    );
    assert!(record.shape.is_some() && record.whole.is_some());
    assert!(record.measurement.unwrap().visual.is_some());
    assert!(record.plan.unwrap().to_svg().starts_with("<svg "));
    let building = record.building.unwrap();
    assert!(building.shape.enterable);
    assert_eq!(record.problems, Vec::<String>::new());
    // the property `map` reaches the rules
    let hall = one(&loaded, "Land_Hall");
    assert_eq!(hall.building.unwrap().kind.category, Category::Church);
}

#[test]
fn the_placement_heights_are_those_of_placement_height() {
    let install = Install::new();
    let loaded = install.load();
    let record = one(&loaded, "Land_House");
    let shape = record.shape.unwrap();
    let whole = record.whole.unwrap().measurement;
    let mut expected = Vec::new();
    for method in [
        Placement::WorldFile,
        Placement::ClassName,
        Placement::ModelPath,
    ] {
        for anchor in [Anchor::AuthorZero, Anchor::LowestPoint] {
            let y = placement_height(&shape, &whole, method, anchor, 1.0).unwrap();
            expected.push((method, anchor, y + 0.0));
        }
    }
    let got: Vec<_> = record
        .places
        .iter()
        .map(|p| (p.method, p.anchor, p.y))
        .collect();
    assert_eq!(got, expected);
}

#[test]
fn a_damaged_model_has_a_problem_and_the_rest_goes_on() {
    let install = Install::new();
    let loaded = install.load();
    let models = select(&loaded, &names(&["broken", "Land_Gone", "Land_House"])).unwrap();
    let (list, warnings) = records(&loaded, &models, &SheetOptions::default());
    assert_eq!(list.len(), 3);
    assert!(!list[0].problems.is_empty() && list[0].shape.is_none() && list[0].plan.is_none());
    assert_eq!(list[1].problems, ["model not found"]);
    assert_eq!(list[1].classes[0].class, "CfgVehicles/Land_Gone");
    assert_eq!(list[2].problems, Vec::<String>::new());
    assert!(
        warnings
            .iter()
            .all(|warning| warning.name == Some("sheet-model"))
    );
    assert_eq!(
        warnings.len(),
        list.iter().map(|r| r.problems.len()).sum::<usize>()
    );
}

#[test]
fn one_and_four_threads_give_the_same_records_and_warnings() {
    let install = Install::new();
    let loaded = install.load();
    let all = select(&loaded, &Selection::All).unwrap();
    // more models than the queue holds
    let models: Vec<String> = all.iter().cycle().take(60).cloned().collect();
    let single = records(&loaded, &models, &SheetOptions::default().with_threads(1));
    let four = records(&loaded, &models, &SheetOptions::default().with_threads(4));
    let order: Vec<_> = single.0.iter().map(|r| r.model.clone()).collect();
    assert_eq!(order, models);
    assert_eq!(single, four);
}

#[test]
fn an_error_of_the_callback_ends_the_run() {
    let install = Install::new();
    let loaded = install.load();
    let models: Vec<String> = select(&loaded, &Selection::All)
        .unwrap()
        .iter()
        .cycle()
        .take(100)
        .cloned()
        .collect();
    let mut calls = 0;
    let error = sheet(
        &loaded,
        &models,
        &SheetOptions::default().with_threads(4),
        &mut |_| {
            calls += 1;
            Err(Error::other("stop here"))
        },
        &mut Warnings::new(),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "stop here");
    assert_eq!(calls, 1);
}

#[test]
fn problems_have_no_local_path() {
    let install = Install::new();
    let loaded = install.load();
    fs::remove_file(install.game.join("addons/structures.pbo")).unwrap();
    let models = [r"dz\structures\house.p3d".to_string()];
    let (list, warnings) = records(&loaded, &models, &SheetOptions::default());
    assert_eq!(list[0].problems, ["the model file cannot be read"]);
    let local = install.tmp.path().display().to_string();
    assert!(!format!("{:?}", list[0].problems).contains(&local));
    // the reason is in the warning, for the person who runs the program
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0].message.contains("structures.pbo"),
        "{warnings:?}"
    );
}
