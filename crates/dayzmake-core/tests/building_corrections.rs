//! The feature `index`: the shipped corrections of building models and the fingerprint of a model.
#![cfg(feature = "index")]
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

use std::io::Cursor;

use dayzmake_core::building::{
    BuildingShape, Category, Correction, CorrectionOptions, CorrectionState, Corrections, Entrance,
    EntranceKind, Field, Fingerprint, KindOptions, MadeFor, Mesh, Meshes, Rect, Style,
    apply_correction, building_shape, fingerprint,
};
use dayzmake_core::p3d::{P3D, Tagg};
use house::house;

#[test]
fn a_moved_wall_door_or_floor_changes_the_fingerprint() {
    let base = fingerprint(&house());
    assert_eq!(fingerprint(&house()), base);
    let text = base.to_string();
    assert!(text.starts_with("1:") && text.len() == 42, "{text}");
    assert_eq!(text.parse::<Fingerprint>().unwrap(), base);
    for bad in [
        "",
        "1:",
        "2:0000000000000000000000000000000000000000",
        "1:zz",
    ] {
        assert!(bad.parse::<Fingerprint>().is_err(), "{bad}");
    }

    let changed = |change: &dyn Fn(&mut Meshes)| {
        let mut meshes = house();
        change(&mut meshes);
        assert_ne!(fingerprint(&meshes), base);
    };
    // a wall
    changed(&|m| m.collision.positions[0][0] += 0.01);
    // the last door is the last block but the roof
    changed(&|m| {
        let door = m
            .collision
            .selections
            .iter()
            .position(|s| s.name == "doors2");
        m.collision.selections.remove(door.unwrap());
    });
    // a triangle that moves into another selection
    changed(&|m| {
        let moved = m.collision.selections[0].triangles.pop().unwrap();
        m.collision.selections[1].triangles.push(moved);
    });
    // another first corner
    changed(&|m| m.collision.triangles[0].rotate_left(1));
    changed(&|m| m.roadway.as_mut().unwrap().positions[0][1] += 0.01);
    changed(&|m| m.roadway = None);
    changed(&|m| m.lift = 0.5);
    changed(&|m| m.collision.selections[0].vertices.push(1));
    changed(&|m| m.collision.selections[0].name.push('x'));
}

/// Turns the order of the triangles around; the selections have the same triangles as before.
fn reverse_triangles(mesh: &mut Mesh) {
    let count = u32::try_from(mesh.triangles.len()).unwrap();
    mesh.triangles.reverse();
    for selection in &mut mesh.selections {
        selection
            .triangles
            .iter_mut()
            .for_each(|t| *t = count - 1 - *t);
        selection.triangles.sort_unstable();
    }
}

#[test]
fn the_order_of_the_triangles_does_not_change_it() {
    let mut meshes = house();
    reverse_triangles(&mut meshes.collision);
    reverse_triangles(meshes.roadway.as_mut().unwrap());
    meshes.collision.selections[0].vertices = vec![2, 1];
    let mut other = house();
    other.collision.selections[0].vertices = vec![1, 2];
    assert_ne!(meshes.collision.triangles, other.collision.triangles);
    assert_eq!(fingerprint(&meshes), fingerprint(&other));
    assert_eq!(
        building_shape(&meshes).unwrap(),
        building_shape(&other).unwrap()
    );
}

#[test]
fn the_name_and_the_visible_mesh_do_not() {
    let bytes = house_mlod::mlod(&house());
    let base = fingerprint(&Meshes::read(&bytes).unwrap().unwrap());
    let mut model = P3D::read(&mut Cursor::new(&bytes)).unwrap();
    let mut visual = model.lods[0].clone();
    visual.resolution = 1.0;
    visual.points[0].coords.0 += 3.0;
    visual.faces[0].texture = "dz\\new.paa".to_string();
    visual
        .taggs
        .push(Tagg::new(1, "#Property#", vec![b'a'; 128]));
    model.lods.push(visual);
    let mut with_visual = Vec::new();
    model.write(&mut with_visual).unwrap();
    assert_ne!(with_visual, bytes);
    let meshes = Meshes::read(&with_visual).unwrap().unwrap();
    assert_eq!(fingerprint(&meshes), base);
}

const PRINT: &str = "1:0123456789abcdef0123456789abcdef01234567";

#[test]
fn the_shipped_file_parses_and_each_entry_has_a_fingerprint() {
    let shipped = Corrections::shipped().unwrap();
    // a later `accept` adds versions and models: no count and no build is fixed here
    assert!(shipped.iter().next().is_some());
    for (path, correction) in shipped.iter() {
        assert!(!correction.made_for.is_empty(), "{path}");
        assert!(
            correction.made_for.iter().all(|m| !m.build.is_empty()),
            "{path}"
        );
        assert_eq!(shipped.get(path), Some(correction));
        assert_eq!(
            shipped.get(&path.to_uppercase().replace('\\', "/")),
            Some(correction)
        );
    }
    let barn = shipped
        .get(r"dz\structures\industrial\farms\barn_metal_big.p3d")
        .unwrap();
    assert_eq!(barn.entrances.as_ref().unwrap().len(), 2);
    let hotel = shipped
        .get(r"dz\structures\specific\hotel\hotel.p3d")
        .unwrap();
    assert_eq!(hotel.category, Some(Category::Special));
    assert_eq!(hotel.style, Some(Style::City));
    assert_eq!(shipped.get("no_such_model.p3d"), None);
}

/// Intact models that were left out as rubble or as copies (#227). A `_nolc` model is no copy: it stays level where
/// the other one follows the slope.
#[test]
fn intact_models_are_not_left_out() {
    let shipped = Corrections::shipped().unwrap();
    for path in [
        r"dz\structures_bliss\industrial\construction\construction_hopper.p3d",
        r"dz\structures_bliss\specific\towers\tower_tc5.p3d",
        r"dz\structures\industrial\mines\mine_hopper_build_nolc.p3d",
        r"dz\structures\specific\castles\castle_bastion_nolc.p3d",
        r"dz\structures\specific\hotel\hotel_damaged.p3d",
    ] {
        assert!(shipped.get(path).is_none_or(|c| !c.exclude), "{path}");
    }
}

#[test]
fn a_file_gives_its_entries_and_the_reviewed_models() {
    let text = format!(
        r#"# a comment
[model.'dz\a.p3d']
made_for = [{{ fingerprint = "{PRINT}", build = "stable 1" }}, {{ fingerprint = "{PRINT}", build = "server 2" }}]
category = "row_house"
style = "rural"
storeys = 2
exclude = true
entrances = [
    {{ at = [1.0, 2], dir = [0, 1.004], width = 1.5, kind = "opening" }},
    {{ at = [0, 0], dir = [-1, 0], width = 1, sill = 0.5, stairs = true }},
]

[reviewed]
'dz/b.p3d' = [{{ fingerprint = "{PRINT}", build = "stable 1" }}]
"#
    );
    let read = Corrections::parse(&text).unwrap();
    let a = read.get(r"DZ\A").unwrap();
    assert_eq!(a.made_for.len(), 2);
    assert_eq!(a.made_for[0].fingerprint.to_string(), PRINT);
    assert_eq!(a.made_for[1].build, "server 2");
    assert_eq!(a.category, Some(Category::RowHouse));
    assert_eq!(a.style, Some(Style::Rural));
    assert_eq!(a.storeys, Some(2));
    assert!(a.exclude);
    // the doors, then the openings; the direction has the length 1
    let ways = a.entrances.as_ref().unwrap();
    assert_eq!(
        (
            ways[0].kind,
            ways[0].at,
            ways[0].dir,
            ways[0].sill,
            ways[0].stairs
        ),
        (EntranceKind::Door, (0.0, 0.0), (-1.0, 0.0), 0.5, true)
    );
    assert_eq!(
        (ways[1].kind, ways[1].dir, ways[1].width),
        (EntranceKind::Opening, (0.0, 1.0), 1.5)
    );
    assert_eq!(read.reviewed(r"dz\b.p3d").unwrap()[0].build, "stable 1");
    assert_eq!(read.reviewed(r"dz\a.p3d"), None);
    assert_eq!(read.iter_reviewed().count(), 1);
    assert_eq!(Corrections::parse("").unwrap(), Corrections::default());
}

#[test]
fn errors_name_the_line() {
    let made = format!(r#"made_for = [{{ fingerprint = "{PRINT}", build = "b" }}]"#);
    let way = |way: &str| format!("[model.'a.p3d']\n{made}\nentrances = [\n  {{ {way} }},\n]\n");
    let entry = |line: &str| format!("\n[model.'a.p3d']\n{made}\n{line}\n");
    let cases: Vec<(String, usize)> = vec![
        ("[model.'a.p3d'\n".into(), 1),
        ("\nunknown = 1\n".into(), 2),
        ("[model.'a.p3d']\nexclude = true\n".into(), 1),
        ("[model.'a.p3d']\nmade_for = []\n".into(), 2),
        (
            "[model.'a.p3d']\nmade_for = [{ fingerprint = \"1:12\", build = \"b\" }]\n".into(),
            2,
        ),
        (
            format!("[model.'a.p3d']\nmade_for = [{{ fingerprint = \"{PRINT}\" }}]\n"),
            2,
        ),
        (
            format!(
                "[model.'a.p3d']\nmade_for = [{{ fingerprint = \"{PRINT}\", build = \"\" }}]\n"
            ),
            2,
        ),
        (entry("weight = 1.0"), 4),
        (entry("category = \"castle\""), 4),
        (entry("style = \"gothic\""), 4),
        (entry("storeys = 0"), 4),
        (entry("storeys = 101"), 4),
        (way("at = [0, 0], dir = [1, 0], width = 0"), 4),
        (way("at = [0, 0], dir = [1, 0], width = -1"), 4),
        (way("at = [0, 0], dir = [1, 0], width = nan"), 4),
        (way("at = [0, 0], dir = [1, 0], width = 1001"), 4),
        (way("at = [0, 0], dir = [1.02, 0], width = 1"), 4),
        (way("at = [0, 0], dir = [0, 0], width = 1"), 4),
        (way("at = [0, 0], dir = [nan, 0], width = 1"), 4),
        (way("at = [1001, 0], dir = [1, 0], width = 1"), 4),
        (way("at = [0, inf], dir = [1, 0], width = 1"), 4),
        (way("at = [0, 0], dir = [1, 0], width = 1, sill = -1001"), 4),
        (
            way("at = [0, 0], dir = [1, 0], width = 1, kind = \"gate\""),
            4,
        ),
        (way("at = [0, 0], dir = [1, 0], width = 1, height = 2"), 4),
        ("\n[model.'A.p3d']\nexclude = true\n".into(), 2),
        (format!("\n[model.'a']\n{made}\n"), 2),
        (format!("\n[model.'\\a.p3d']\n{made}\n"), 2),
        (
            format!("[model.'x\\a.p3d']\n{made}\n\n[model.'x/a.p3d']\n{made}\n"),
            4,
        ),
        (
            format!(
                "[model.'a.p3d']\n{made}\n\n[reviewed]\n'a.p3d' = [{{ fingerprint = \"{PRINT}\", build = \"b\" }}]\n"
            ),
            5,
        ),
        ("[reviewed]\n'a.p3d' = []\n".into(), 2),
    ];
    for (text, line) in cases {
        let error = Corrections::parse(&text).unwrap_err().to_string();
        assert!(error.contains(&format!("line {line}:")), "{text}: {error}");
    }
    let many = "{ at = [0, 0], dir = [1, 0], width = 1 },".repeat(33);
    let error = Corrections::parse(&entry(&format!("entrances = [{many}]"))).unwrap_err();
    assert!(error.to_string().contains("32"), "{error}");
    // text of the file cannot drive a terminal
    let error = Corrections::parse("\"\\u001b\" = 1\n").unwrap_err();
    assert!(!error.to_string().contains('\u{1b}'), "{error}");
}

#[test]
fn an_error_does_not_repeat_a_long_text_of_the_file() {
    let long = "k".repeat(100_000);
    for text in [
        format!("\n{long} = 1\n"),
        format!("\n[model.'{long}']\nexclude = true\n"),
        format!("\n[model.'a.p3d']\ncategory = \"{long}\"\n"),
    ] {
        let error = Corrections::parse(&text).unwrap_err().to_string();
        assert!(error.len() < 600, "{}", error.len());
        assert!(error.contains("line "), "{error}");
    }
}

/// A shape of 4 m x 4 m and 9 m high, with one way in.
fn square() -> BuildingShape {
    let rect = Rect::new((0.0, 0.0), (1.0, 0.0), (2.0, 2.0));
    let outline = vec![(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)];
    let mut shape = BuildingShape::new(rect, outline, 9.0);
    shape.entrances = vec![Entrance::new(
        (0.0, -2.0),
        (0.0, -1.0),
        1.0,
        EntranceKind::Door,
    )];
    shape.enterable = true;
    shape
}

#[test]
fn apply_correction_gives_computed_and_corrected_values() {
    let path = r"dz\structures\x\a.p3d";
    let usage = KindOptions::default().with_usage(vec!["Farm".to_string()]);
    let none = apply_correction(path, square(), &CorrectionOptions::new(usage.clone()));
    assert_eq!(none.correction, CorrectionState::None);
    // the loot usages of the caller reach the rules
    assert_eq!(none.kind.style, Style::Rural);
    assert_eq!(
        (none.shape, none.kind),
        (none.computed.shape, none.computed.kind)
    );

    let made = fingerprint(&house());
    let correction = Correction::new(vec![MadeFor::new(made, "b")])
        .with_category(Category::Shed)
        .with_entrances(Vec::new());
    let options = CorrectionOptions::new(usage).with_correction(&correction, made);
    let current = apply_correction(path, square(), &options);
    assert_eq!(current.correction, CorrectionState::Current);
    assert_eq!(current.corrected, [Field::Category, Field::Entrances]);
    assert!(!current.shape.enterable && current.computed.shape.enterable);
    assert_eq!(
        (current.kind.storeys, current.computed.kind.storeys),
        (1, 3)
    );
    assert_eq!(current.kind.style, Style::Rural);

    // another version: the hall of the category still has one storey, and the entrances stay
    let other = fingerprint(&Meshes::new(Mesh::default(), None, 0.0));
    let options =
        CorrectionOptions::new(KindOptions::default()).with_correction(&correction, other);
    let outdated = apply_correction(path, square(), &options);
    assert_eq!(outdated.correction, CorrectionState::Outdated);
    assert_eq!(outdated.corrected, [Field::Category]);
    assert_eq!(
        (outdated.kind.storeys, outdated.computed.kind.storeys),
        (1, 3)
    );
    assert_eq!(outdated.shape, outdated.computed.shape);
}

#[test]
fn limits_of_the_file() {
    let line = |i: usize| format!("'{i}.p3d' = [{{ fingerprint = \"{PRINT}\", build = \"b\" }}]\n");
    let entries = |n: usize| format!("[reviewed]\n{}", (0..n).map(line).collect::<String>());
    assert_eq!(
        Corrections::parse(&entries(10_000))
            .unwrap()
            .iter_reviewed()
            .count(),
        10_000
    );
    let error = Corrections::parse(&entries(10_001)).unwrap_err();
    assert!(error.to_string().contains("10000"), "{error}");
    let full = "#".repeat(1 << 20);
    assert!(Corrections::parse(&full).is_ok());
    let error = Corrections::parse(&format!("{full}#")).unwrap_err();
    assert!(error.to_string().contains("1 MiB"), "{error}");
}

/// The records of a sheet with corrections, of a synthetic install.
#[cfg(feature = "render")]
mod records {
    use std::fs::{self, File};

    use dayzmake_core::building::{
        Building, Category, CorrectionState, Corrections, Field, Meshes, Style, fingerprint,
    };
    use dayzmake_core::index::cache::CacheOptions;
    use dayzmake_core::index::load::{LoadOptions, load};
    use dayzmake_core::index::steam::Branch;
    use dayzmake_core::pbo::PBO;
    use dayzmake_core::sheet::{ModelRecord, SheetOptions, sheet};
    use dayzmake_core::warning::Warnings;

    use super::house::{house, model, wall};
    use super::house_mlod::mlod;

    const HOUSE: &str = r"dz\structures\residential\houses\a.p3d";

    /// A closed room of 6 m x 6 m and 9 m high.
    fn tower() -> Meshes {
        let mut walls = [
            wall(-3.0, -3.0, 3.0, -3.0),
            wall(-3.0, 3.0, 3.0, 3.0),
            wall(-3.0, -3.0, -3.0, 3.0),
            wall(3.0, -3.0, 3.0, 3.0),
        ];
        for wall in &mut walls {
            wall.1[1] = 9.0;
        }
        model(&walls, &[], &[])
    }

    /// The record of `meshes` as the model [`HOUSE`], with these corrections.
    fn record(meshes: &Meshes, corrections: Option<Corrections>) -> ModelRecord {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        fs::create_dir_all(game.join("addons")).unwrap();
        fs::create_dir_all(tmp.path().join("cache")).unwrap();
        let write = |name: &str, prefix: &str, entry: &str, data: Vec<u8>| {
            let mut pbo = PBO::new();
            pbo.set_header_extension("prefix", prefix);
            pbo.insert_entry(entry, data).unwrap();
            pbo.write(&mut File::create(game.join("addons").join(name)).unwrap())
                .unwrap();
        };
        write(
            "config.pbo",
            "dz\\cfg",
            "config.cpp",
            b"class CfgVehicles {};".to_vec(),
        );
        write(
            "s.pbo",
            "dz\\structures",
            "residential\\houses\\a.p3d",
            mlod(meshes),
        );
        let cache = CacheOptions::new(tmp.path().join("cache"), "test");
        let options = LoadOptions::new(cache, Branch::Stable, "b");
        let loaded = load(&game, &[], &options, &mut Warnings::new()).unwrap();
        let mut records = Vec::new();
        sheet(
            &loaded,
            &[HOUSE.to_string()],
            &SheetOptions::default().with_corrections(corrections),
            &mut |record| {
                records.push(record);
                Ok(())
            },
            &mut Warnings::new(),
        )
        .unwrap();
        records.remove(0)
    }

    /// Corrections of [`HOUSE`] with these lines, made for `meshes`.
    fn made_for(meshes: &Meshes, lines: &str) -> Corrections {
        // as the finder reads it from the file
        let read = Meshes::read(&mlod(meshes)).unwrap().unwrap();
        Corrections::parse(&format!(
            "[model.'{HOUSE}']\nmade_for = [{{ fingerprint = \"{}\", build = \"b\" }}]\n{lines}",
            fingerprint(&read)
        ))
        .unwrap()
    }

    const ALL: &str = r#"category = "shop"
style = "city"
storeys = 3
exclude = true
entrances = [{ at = [5.0, 0.0], dir = [1, 0], width = 2.0, sill = 0.3, kind = "opening" }]
"#;

    fn plain(meshes: &Meshes) -> Building {
        record(meshes, None).building.unwrap()
    }

    #[test]
    fn a_model_without_a_correction_has_the_computed_values() {
        let found = record(&house(), Some(Corrections::default()));
        let building = found.building.unwrap();
        assert_eq!(building.correction, CorrectionState::None);
        assert_eq!(building.corrected, Vec::<Field>::new());
        assert!(!building.excluded);
        assert_eq!(building.shape, building.computed.shape);
        assert_eq!(building.kind, building.computed.kind);
        // the default has the shipped ones, which do not name this model
        assert_eq!(
            SheetOptions::default().corrections,
            Some(Corrections::shipped().unwrap())
        );
    }

    #[test]
    fn a_current_correction_wins() {
        let found = record(&house(), Some(made_for(&house(), ALL)));
        assert!(found.is_building);
        let building = found.building.unwrap();
        assert_eq!(building.correction, CorrectionState::Current);
        assert_eq!(
            building.corrected,
            [
                Field::Category,
                Field::Style,
                Field::Storeys,
                Field::Entrances,
                Field::Exclusion
            ]
        );
        assert!(building.excluded);
        assert_eq!(building.kind.category, Category::Shop);
        assert_eq!(building.kind.style, Style::City);
        assert_eq!(building.kind.storeys, 3);
        assert_eq!(building.shape.entrances.len(), 1);
        assert_eq!(building.shape.entrances[0].at, (5.0, 0.0));
        assert!(building.shape.enterable);
        // the plan has the corrected way in only
        let svg = found.plan.unwrap().to_svg();
        assert_eq!(svg.matches("<g class=\"opening\">").count(), 1);
        assert!(!svg.contains("<g class=\"door\">"));
    }

    #[test]
    fn an_outdated_correction_keeps_category_style_and_exclusion_only() {
        // made for another version of the model
        let found = record(&house(), Some(made_for(&tower(), ALL)));
        let building = found.building.unwrap();
        assert_eq!(building.correction, CorrectionState::Outdated);
        assert_eq!(
            building.corrected,
            [Field::Category, Field::Style, Field::Exclusion]
        );
        assert!(building.excluded);
        assert_eq!(building.kind.category, Category::Shop);
        assert_eq!(building.kind.style, Style::City);
        assert_eq!(building.shape, building.computed.shape);
        assert_eq!(building.kind.storeys, building.computed.kind.storeys);
        assert!(found.plan.unwrap().to_svg().contains("<g class=\"door\">"));
    }

    #[test]
    fn computed_values_are_always_there() {
        let computed = plain(&house()).computed;
        for meshes in [house(), tower()] {
            let building = record(&house(), Some(made_for(&meshes, ALL)))
                .building
                .unwrap();
            assert_eq!(building.computed, computed);
            assert_ne!(building.kind, computed.kind);
        }
    }

    #[test]
    fn corrected_storeys_decide_about_the_category_without_a_corrected_one() {
        assert_eq!(plain(&house()).kind.category, Category::House);
        let building = record(&house(), Some(made_for(&house(), "storeys = 5\n")))
            .building
            .unwrap();
        assert_eq!(building.kind.category, Category::Apartment);
        assert_eq!(building.kind.storeys, 5);
        assert_eq!(building.corrected, [Field::Storeys]);
    }

    #[test]
    fn a_corrected_hall_has_one_storey() {
        assert_eq!(plain(&tower()).kind.storeys, 3);
        let corrections = made_for(&tower(), "category = \"warehouse\"\n");
        let building = record(&tower(), Some(corrections)).building.unwrap();
        assert_eq!(building.kind.storeys, 1);
    }

    #[test]
    fn an_outdated_hall_has_one_storey() {
        let corrections = made_for(&house(), "category = \"warehouse\"\n");
        let building = record(&tower(), Some(corrections)).building.unwrap();
        assert_eq!(building.correction, CorrectionState::Outdated);
        assert_eq!(building.corrected, [Field::Category]);
        assert_eq!(
            (building.kind.storeys, building.computed.kind.storeys),
            (1, 3)
        );
    }

    #[test]
    fn an_empty_entrance_list_is_not_enterable() {
        assert!(plain(&house()).shape.enterable);
        let found = record(&house(), Some(made_for(&house(), "entrances = []\n")));
        let building = found.building.unwrap();
        assert!(!building.shape.enterable);
        assert_eq!(building.shape.entrances.len(), 0);
        assert!(building.computed.shape.enterable);
        assert!(!found.plan.unwrap().to_svg().contains("<g class=\"door\">"));
    }
}
