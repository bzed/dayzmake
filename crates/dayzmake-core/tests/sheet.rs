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
use std::sync::Arc;

use dayzmake_core::building::{BuildingFilter, Category, Meshes};
use dayzmake_core::index::cache::CacheOptions;
use dayzmake_core::index::load::{LoadOptions, Loaded, load};
use dayzmake_core::index::mods::{ModSource, ModSpec, resolve_mod};
use dayzmake_core::index::steam::Branch;
use dayzmake_core::measure::{Anchor, Placement, placement_height};
use dayzmake_core::odol::RESOLUTION_GEOMETRY;
use dayzmake_core::p3d::{P3D, Tagg};
use dayzmake_core::pbo::PBO;
use dayzmake_core::sheet::{
    ModelRecord, PictureOptions, PictureState, SelectOptions, Selection, SheetOptions, select,
    sheet,
};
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
    class Land_Gone_Too : HouseNoDestruct { scope = 2; model = "\DZ\Structures\Gone.p3d"; };
    class Land_Hall_Too : Land_Hall {
        scope = 1;
        displayName = "Hall";
        descriptionShort = "A hall.";
        model = "\DZ\Structures\HALL.p3d";
    };
    class Land_Texts : HouseNoDestruct {
        scope = 0;
        displayName = "Shared name";
        descriptionShort = "One text for three classes.";
        model = "\dz\structures\texts.p3d";
    };
    class Land_Texts_A : Land_Texts { scope = 2; };
    class Land_Texts_B : Land_Texts { scope = 0; };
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
                ("texts.p3d", &block(5.0, 1.0, 5.0)),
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

    /// With a second mod that replaces a building of the game by a PBO with the prefix of the game's, and adds
    /// a model at a new path there.
    fn load_replaced(&self) -> Loaded {
        let dir = self.tmp.path().join("@replace");
        let room = p3d(&room(), None);
        write_pbo(
            &dir,
            "replace.pbo",
            "dz\\structures",
            &[("house.p3d", &room), ("new.p3d", &room)],
        );
        self.load_mods(&["@mod", "@replace"])
    }

    fn load(&self) -> Loaded {
        self.load_mods(&["@mod"])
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
}

fn pick(loaded: &Loaded, selection: &Selection) -> Result<Vec<String>, Error> {
    select(loaded, selection, &SelectOptions::default())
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
    let models = pick(loaded, &names(&[name])).unwrap();
    let (mut list, _) = records(loaded, &models, &SheetOptions::default());
    assert_eq!(list.len(), 1, "{models:?}");
    list.remove(0)
}

fn buildings(loaded: &Loaded) -> Vec<String> {
    pick(loaded, &Selection::Buildings(BuildingFilter::default())).unwrap()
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
    let all = pick(&loaded, &Selection::All).unwrap();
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
        assert_eq!(pick(&loaded, &names(&[&path])).unwrap(), [path]);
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
        assert_eq!(pick(&loaded, &names(&[name])).unwrap(), house, "{name}");
    }
    // each model once, sorted
    let both = names(&[r"structures\\h", "Land_House"]);
    assert_eq!(
        pick(&loaded, &both).unwrap(),
        [r"dz\structures\hall.p3d", r"dz\structures\house.p3d"]
    );
}

#[test]
fn a_name_without_a_match_is_an_error_that_names_it() {
    let install = Install::new();
    let loaded = install.load();
    for name in ["no_such_thing", "a(b", ""] {
        let error = pick(&loaded, &names(&["Land_House", name])).unwrap_err();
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
    let models = pick(&loaded, &names(&["broken", "Land_Gone", "Land_House"])).unwrap();
    let (list, warnings) = records(&loaded, &models, &SheetOptions::default());
    assert_eq!(list.len(), 3);
    assert!(!list[0].problems.is_empty() && list[0].shape.is_none() && list[0].plan.is_none());
    assert_eq!(list[1].problems, ["model not found"]);
    // no pictures were asked for, and no missing mesh is the reason of a missing plan
    assert!(
        list.iter()
            .all(|r| r.picture_state == PictureState::NotAsked)
    );
    assert!(list.iter().all(|r| !r.no_collision_mesh));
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
    let all = pick(&loaded, &Selection::All).unwrap();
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
    let models: Vec<String> = pick(&loaded, &Selection::All)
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

#[test]
fn a_pattern_that_does_not_compile_has_its_reason_in_the_error() {
    let install = Install::new();
    let loaded = install.load();
    let error = pick(&loaded, &names(&["a(b"])).unwrap_err().to_string();
    assert!(error.contains("unclosed group"), "{error}");
}

#[test]
fn a_mod_that_replaces_a_building_of_the_game_is_its_source() {
    let install = Install::new();
    let loaded = install.load_replaced();
    let selected = buildings(&loaded);
    let house = r"dz\structures\house.p3d".to_string();
    assert!(selected.contains(&house), "{selected:?}");
    // a new path below the roots is selected by its path, without a class
    assert!(selected.contains(&r"dz\structures\new.p3d".to_string()));
    let (list, _) = records(&loaded, &[house], &SheetOptions::default());
    assert_eq!(list[0].source, "_replace");
    assert!(list[0].is_building);
}

#[test]
fn a_model_has_one_spelling() {
    let install = Install::new();
    let loaded = install.load();
    // two classes write the path in two cases, and one of the models is not there
    let both = names(&["Land_Hall", "Land_Hall_Too", r"DZ\STRUCTURES\HALL.P3D"]);
    assert_eq!(pick(&loaded, &both).unwrap(), [r"dz\structures\hall.p3d"]);
    let gone = pick(&loaded, &names(&["Land_Gone", "Land_Gone_Too"])).unwrap();
    assert_eq!(gone.len(), 1);
    assert!(
        gone[0].to_lowercase() == r"dz\structures\gone.p3d",
        "{gone:?}"
    );
    let (list, _) = records(&loaded, &gone, &SheetOptions::default());
    assert_eq!(list[0].classes.len(), 2);
}

#[test]
fn a_class_use_has_the_texts_of_the_class() {
    let install = Install::new();
    let record = one(&install.load(), "Land_Hall_Too");
    let class = &record.classes[1];
    assert_eq!(class.class, "CfgVehicles/Land_Hall_Too");
    assert_eq!(&*class.display_name, "Hall");
    assert_eq!(&*class.description, "A hall.");
    assert!(!class.all_parts_hidden);
}

#[test]
fn two_classes_with_one_inherited_text_share_it() {
    let install = Install::new();
    let record = one(&install.load(), "Land_Texts_A");
    let classes: Vec<_> = record.classes.iter().map(|c| c.class.as_str()).collect();
    assert_eq!(
        classes,
        [
            "CfgVehicles/Land_Texts",
            "CfgVehicles/Land_Texts_A",
            "CfgVehicles/Land_Texts_B"
        ]
    );
    // the three classes inherit the texts of `Land_Texts`: the record keeps one copy of them
    let first = &record.classes[0];
    assert_eq!(&*first.display_name, "Shared name");
    assert_eq!(&*first.description, "One text for three classes.");
    for class in &record.classes[1..] {
        assert!(
            Arc::ptr_eq(&class.display_name, &first.display_name),
            "{}",
            class.class
        );
        assert!(
            Arc::ptr_eq(&class.description, &first.description),
            "{}",
            class.class
        );
    }
}

#[test]
fn is_building_is_the_rule_of_the_selection() {
    let install = Install::new();
    let loaded = install.load();
    let all = pick(&loaded, &Selection::All).unwrap();
    let (list, _) = records(&loaded, &all, &SheetOptions::default());
    let marked: Vec<_> = list
        .iter()
        .filter(|record| record.is_building)
        .map(|record| record.model.as_str())
        .collect();
    // the selection has the broken model too, which has no shape
    assert_eq!(
        marked,
        [
            r"dz\structures\hall.p3d",
            r"dz\structures\house.p3d",
            r"my\mod\cabin.p3d"
        ]
    );
    // a room outside the roots has a shape and is none
    let shed = one(&loaded, r"dz\gear\shed.p3d");
    assert!(shed.building.is_some() && !shed.is_building);
    let roots = BuildingFilter::default().with_roots(vec![r"dz\gear".to_string()]);
    let options = SheetOptions::default().with_buildings(roots);
    let (list, _) = records(&loaded, &[shed.model], &options);
    assert!(list[0].is_building);
}

#[test]
fn one_and_four_threads_select_the_same() {
    let install = Install::new();
    let loaded = install.load();
    let selection = Selection::Buildings(BuildingFilter::default());
    let one = select(
        &loaded,
        &selection,
        &SelectOptions::default().with_threads(1),
    )
    .unwrap();
    let four = select(
        &loaded,
        &selection,
        &SelectOptions::default().with_threads(4),
    )
    .unwrap();
    assert_eq!(one, four);
}

#[test]
fn the_classes_are_in_the_order_of_their_class_paths() {
    let install = Install::new();
    write_pbo(
        &install.tmp.path().join("@order"),
        "order.pbo",
        "order",
        &[(
            "config.cpp",
            br#"class CfgVehicles {
                    class alpha { scope = 2; model = "\dz\gear\shed.p3d"; };
                    class Mike { scope = 2; model = "\dz\gear\shed.p3d"; };
                };
                class CfgNonAIVehicles {
                    class Zulu { scope = 2; model = "\dz\gear\shed.p3d"; };
                };"#,
        )],
    );
    let record = one(&install.load_mods(&["@order"]), r"dz\gear\shed.p3d");
    let classes: Vec<_> = record.classes.iter().map(|c| c.class.as_str()).collect();
    assert_eq!(
        classes,
        [
            "CfgNonAIVehicles/Zulu",
            "CfgVehicles/alpha",
            "CfgVehicles/Mike"
        ]
    );
}

#[test]
fn a_model_that_changed_after_the_load_has_a_problem() {
    let install = Install::new();
    let loaded = install.load();
    // another model at the same path
    write_pbo(
        &install.game,
        "structures.pbo",
        "dz\\structures",
        &[("house.p3d", &p3d(&room(), None))],
    );
    let models = [r"dz\structures\house.p3d".to_string()];
    let (list, warnings) = records(&loaded, &models, &SheetOptions::default());
    let record = &list[0];
    assert_eq!(
        record.problems,
        ["the model file changed after it was indexed"]
    );
    assert!(record.plan.is_none() && record.building.is_none() && !record.is_building);
    // what the index read stays
    assert!(record.shape.is_some() && record.measurement.is_some());
    assert_eq!(warnings.len(), 1);
    let pictures = PictureOptions::new(install.tmp.path().join("pictures"), "test");
    let options = SheetOptions::default().with_pictures(pictures);
    let (list, _) = records(&loaded, &models, &options);
    assert_eq!(list[0].pictures, []);
    assert_eq!(list[0].picture_state, PictureState::Failed);
    // a new load has the new file
    let record = one(&install.load(), "Land_House");
    assert_eq!(record.problems, Vec::<String>::new());
    assert!(record.plan.is_some());
}
