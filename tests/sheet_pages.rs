//! The static pages of a catalogue of models (`dayzmake::sheet`).
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::case_sensitive_file_extension_comparisons,
    reason = "tests; a failure is the point"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use dayzmake::sheet::{GeneratedFile, PageOptions, Pages};
use dayzmake_core::building::{
    Building, BuildingShape, Category, CorrectionState, Entrance, EntranceKind, Field, InnerDoor,
    Kind, Meshes, Rect, Style,
};
use dayzmake_core::index::catalogue::Whole;
use dayzmake_core::measure::{Anchor, Bounds, Ground, Measurement, ModelShape, Placement};
use dayzmake_core::plan::{Plan, PlanOptions, marks_of};
use dayzmake_core::sheet::{ClassUse, ModelRecord, Picture, PictureState, Place, ProxyUse, Shot};

#[path = "../crates/dayzmake-core/tests/support/house.rs"]
#[expect(clippy::unwrap_used, reason = "helpers of the tests")]
mod house;
#[path = "../crates/dayzmake-core/tests/support/house_mlod.rs"]
mod house_mlod;

fn shape(half: (f64, f64)) -> BuildingShape {
    let mut shape = BuildingShape::new(
        Rect::new((0.0, 0.0), (1.0, 0.0), half),
        vec![
            (-half.0, -half.1),
            (half.0, -half.1),
            (half.0, half.1),
            (-half.0, half.1),
        ],
        6.1,
    );
    let mut door = Entrance::new((1.0, -half.1), (0.0, -1.0), 1.2, EntranceKind::Door);
    door.sill = 0.49;
    door.stairs = true;
    let opening = Entrance::new((half.0, 0.5), (1.0, 0.0), 2.0, EntranceKind::Opening);
    shape.entrances = vec![door, opening];
    shape.inner_doors = vec![InnerDoor::new((0.0, 0.0), (1.0, 0.0), 0.9, 0.1, 2.1)];
    shape.enterable = true;
    shape.depth = 0.35;
    shape.floor = Some(0.45);
    shape
}

fn building(category: Category, half: (f64, f64)) -> Building {
    Building::new(shape(half), Kind::new(category, Style::Village, 1))
}

/// A record of a building with everything that a record can have.
fn record(model: &str, category: Category, half: (f64, f64)) -> ModelRecord {
    let mut record = ModelRecord::new(model);
    record.source = "vanilla".to_string();
    record.classes = vec![
        ClassUse::new("CfgVehicles/Land_House", "vanilla")
            .with_placeable(true)
            .with_reversed(true)
            .with_texts("A village house", "Two rooms"),
    ];
    let meshes: Meshes = house::house();
    let shape_of_model = ModelShape::read(&house_mlod::mlod(&meshes)).unwrap();
    let mut shape_of_model = shape_of_model;
    shape_of_model.roadway_heights = vec![0.45, 3.0];
    // an axis: two points in one selection
    shape_of_model.memory_points = vec![(
        "door1_axis".to_string(),
        vec![[1.0, 1.5, -2.0], [1.0, 0.5, -2.0]],
    )];
    shape_of_model.center = Some([0.0, 2.0, 0.0]);
    shape_of_model.binarized_center = Some([0.0, 2.5, 0.0]);
    record.shape = Some(shape_of_model);
    let mut measurement = Measurement::default();
    measurement.visual = Some(Bounds::new([-6.0, -0.3, -3.0], [6.0, 5.8, 3.0]));
    measurement.collision = Some(Bounds::new([-5.9, -0.3, -2.9], [5.9, 5.7, 2.9]));
    measurement.ground = Some(Ground::Offset(0.3));
    record.measurement = Some(measurement);
    let mut whole = Whole::default();
    whole.measurement = measurement;
    whole.measurement.visual = Some(Bounds::new([-6.0, -0.3, -3.5], [6.0, 5.8, 3.0]));
    whole.left_out = vec!["dz\\gear\\lamp.p3d".to_string()];
    record.whole = Some(whole);
    record.places = vec![
        Place::new(Placement::WorldFile, Anchor::AuthorZero, 2.0),
        Place::new(Placement::ClassName, Anchor::AuthorZero, 2.0),
        Place::new(Placement::ModelPath, Anchor::LowestPoint, 2.3),
    ];
    record.proxies = vec![ProxyUse::new("dz\\gear\\stove.p3d", 2, true, false)];
    let building = building(category, half);
    record.plan = Some(
        Plan::new(
            &meshes,
            Some(&building.shape.rect),
            &marks_of(&building.shape, 1.2),
            &PlanOptions::default(),
        )
        .unwrap(),
    );
    record.building = Some(building);
    record.is_building = true;
    record.picture_state = PictureState::Drawn;
    record.pictures = Shot::SIX
        .iter()
        .enumerate()
        .map(|(at, shot)| {
            Picture::new(
                shot.name,
                PathBuf::from("/home/someone/secret/cache").join(format!("{at}.webp")),
                format!("{at:040x}"),
            )
        })
        .collect();
    record
}

fn options() -> PageOptions {
    PageOptions::new("Building models", "1.29.1").with_mods(vec!["@SomeMod".to_string()])
}

fn pages(records: &[ModelRecord]) -> BTreeMap<String, String> {
    pages_with(options(), records)
}

fn pages_with(options: PageOptions, records: &[ModelRecord]) -> BTreeMap<String, String> {
    let mut pages = Pages::new(options);
    let mut files: Vec<GeneratedFile> = Vec::new();
    for record in records {
        files.extend(pages.add(record).unwrap());
    }
    pages
        .finish(&mut |file| {
            files.push(file);
            Ok(())
        })
        .unwrap();
    let mut all = BTreeMap::new();
    for file in files {
        let text = String::from_utf8(file.body).unwrap();
        assert!(
            all.insert(file.path.clone(), text).is_none(),
            "twice: {}",
            file.path
        );
    }
    all
}

/// The pages of the models, by path.
fn model_pages(files: &BTreeMap<String, String>) -> Vec<(&String, &String)> {
    files
        .iter()
        .filter(|(path, _)| path.starts_with("m/"))
        .collect()
}

fn one_model_page(records: &[ModelRecord]) -> String {
    let files = pages(records);
    let found = model_pages(&files);
    assert_eq!(found.len(), 1);
    found[0].1.clone()
}

fn count(text: &str, part: &str) -> usize {
    text.matches(part).count()
}

#[test]
fn file_names_never_collide() {
    let records: Vec<ModelRecord> = [
        "dz\\a\\House_1.p3d",
        "dz\\b\\house_1.p3d",
        "dz\\a\\house-1.p3d",
        "dz\\a\\house 1.p3d",
        "dz\\a\\h\u{f6}use_1.p3d",
        "dz\\a\\con.p3d",
        "dz\\a\\...p3d",
    ]
    .iter()
    .map(|model| record(model, Category::House, (6.0, 3.0)))
    .collect();
    let files = pages(&records);
    let found = model_pages(&files);
    assert_eq!(found.len(), records.len());
    let lower: BTreeSet<String> = found.iter().map(|(path, _)| path.to_lowercase()).collect();
    assert_eq!(lower.len(), records.len());
    for (path, _) in found {
        let name = path
            .strip_prefix("m/")
            .unwrap()
            .strip_suffix(".html")
            .unwrap();
        assert!(
            name.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
            "{name}"
        );
        let (_, hash) = name.rsplit_once('_').unwrap();
        assert_eq!(hash.len(), 40, "{name}");
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{name}");
    }
    // the case of a path does not make a second model
    let upper = pages(&[record("DZ\\A\\HOUSE_1.p3d", Category::House, (6.0, 3.0))]);
    let lower = pages(&[record("dz\\a\\house_1.p3d", Category::House, (6.0, 3.0))]);
    assert_eq!(model_pages(&upper)[0].0, model_pages(&lower)[0].0);
}

#[test]
fn the_list_has_plan_two_pictures_sizes_and_doors() {
    let files = pages(&[record("dz\\s\\house_1w10.p3d", Category::House, (6.0, 3.0))]);
    let index = &files["index.html"];
    assert_eq!(count(index, "src=\"plan/"), 1, "{index}");
    assert_eq!(count(index, "src=\"img/"), 2);
    // the angled views, from the front and from the back
    assert!(index.contains(&format!("img/{:040x}.webp", 4)));
    assert!(index.contains(&format!("img/{:040x}.webp", 5)));
    assert!(
        index.contains("12.0 \u{d7} 6.0 m, highest point 6.1 m above the zero, 1 storey"),
        "{index}"
    );
    assert!(index.contains("can be entered"));
    assert!(index.contains("1 door, 1 opening"));
    assert!(index.contains("Door to -z at x 1.00, z -3.00, 1.20 m wide, sill 0.49 m, steps"));
    assert!(index.contains("Opening to +x at x 6.00, z 0.50, 2.00 m wide, sill 0.00 m"));
    assert!(index.contains("dz\\s\\house_1w10.p3d"));
    assert!(index.contains("Inner door at x 0.00, z 0.00, 0.90 m wide, sill 0.10 m"));
    assert!(index.contains("href=\"m/house_1w10_"));
    // the plan links to the drawing itself, and it is never inline
    assert!(index.contains("href=\"plan/"));
    assert!(!index.contains("class=\"plan\""));
    assert!(index.contains("A village house"));
    assert!(index.contains("@SomeMod") && index.contains("1.29.1"));
}

#[test]
fn the_model_page_has_six_pictures_and_every_measurement() {
    let page = one_model_page(&[record("dz\\s\\house_1w10.p3d", Category::House, (6.0, 3.0))]);
    assert_eq!(count(&page, "src=\"../img/"), 6, "{page}");
    for side in [
        "Front, seen from -z",
        "Right, seen from -x",
        "Back, seen from +z",
        "Left, seen from +x",
        "Angled from the front",
        "Angled from the back",
    ] {
        assert!(page.contains(side), "{side}");
    }
    for label in [
        "Name",
        "Model",
        "Size",
        "Collision",
        "With parts",
        "Parts",
        "Origin",
        "Ground",
        "To place",
        "Roadway heights",
        "Memory points",
        "Animations",
        "Proxies",
        "Classes",
        "Centre",
        "Binarized centre",
        "Outline",
        "Smallest rectangle",
        "Foundation depth",
        "Floor",
        "Highest point",
        "Storeys",
        "Category",
        "Style",
    ] {
        assert!(
            page.contains(&format!(">{label}<")),
            "no label {label}: {page}"
        );
    }
    for value in [
        // visible size and box, collision, with parts
        "W 12.00 (x), H 6.10 (y), L 6.00 (z) m",
        "from (-6.00, -0.30, -3.00) to (6.00, 5.80, 3.00)",
        "from (-6.00, 1.70, -3.00) to (6.00, 7.80, 3.00)",
        "W 11.80, H 6.00, L 5.80 m",
        "from (-5.90, -0.30, -2.90) to (5.90, 5.70, 2.90)",
        "W 12.00, H 6.10, L 6.50 m",
        "dz\\gear\\lamp.p3d",
        "(0.00, 2.00, 0.00)",
        "(0.00, 2.50, 0.00)",
        "author\u{2019}s zero is 0.30 m above the lowest point",
        "World file or class name (SetPosition, spawner, .dze): y = ground + 2.00",
        "y = ground + 2.30",
        "door1_axis",
        "(1.00, 1.50, -2.00)",
        "(1.00, 0.50, -2.00)",
        "dz\\gear\\stove.p3d",
        "attachment slot",
        "CfgVehicles/Land_House",
        "turned by 180 degrees",
        "0.35 m",
        "0.45 m",
        "village",
        "house",
        "Outline",
    ] {
        assert!(page.contains(value), "no value {value}: {page}");
    }
}

#[test]
fn the_door_table_has_place_direction_width_sill_steps_and_kind() {
    let page = one_model_page(&[record("dz\\s\\house_1w10.p3d", Category::House, (6.0, 3.0))]);
    for head in [
        "No.",
        "Kind",
        "x",
        "z",
        "Direction",
        "Width",
        "Sill",
        "Steps",
    ] {
        assert!(
            page.contains(&format!("<th scope=\"col\">{head}</th>")),
            "{head}"
        );
    }
    let row = |number: u8, cells: [&str; 7]| {
        format!(
            "<tr><th scope=\"row\">{number}</th><td>{}</td></tr>",
            cells.join("</td><td>")
        )
    };
    for expected in [
        row(
            1,
            [
                "Outside door",
                "1.00",
                "-3.00",
                "-z (front)",
                "1.20 m",
                "0.49 m",
                "yes",
            ],
        ),
        row(
            2,
            [
                "Opening",
                "6.00",
                "0.50",
                "+x (left)",
                "2.00 m",
                "0.00 m",
                "no",
            ],
        ),
        row(
            3,
            [
                "Inner door",
                "0.00",
                "0.00",
                "across x",
                "0.90 m",
                "0.10 m",
                "-",
            ],
        ),
    ] {
        assert!(page.contains(&expected), "no row {expected}: {page}");
    }
    assert!(page.contains("leads to a floor"));
    // the numbers of the table are on the plan
    let overlay = page.split("class=\"numbers\"").nth(1).unwrap();
    let overlay = overlay.split("</svg>").next().unwrap();
    for number in 1..=3 {
        assert!(overlay.contains(&format!(">{number}</text>")), "{overlay}");
    }
}

#[test]
fn corrected_and_outdated_values_are_marked() {
    let mut corrected = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let found = corrected.building.as_mut().unwrap();
    found.kind.category = Category::Shed;
    found.correction = CorrectionState::Current;
    found.corrected = vec![Field::Category, Field::Entrances];
    found.computed.shape.entrances.truncate(1);
    let files = pages(&[corrected]);
    let index = &files["index.html"];
    assert!(index.contains("Corrected: category, doors"), "{index}");
    let page = model_pages(&files)[0].1;
    assert!(page.contains("shed (corrected; computed: house)"), "{page}");
    assert!(page.contains("Computed doors and openings"), "{page}");

    let mut outdated = record("dz\\s\\b.p3d", Category::House, (6.0, 3.0));
    let found = outdated.building.as_mut().unwrap();
    found.correction = CorrectionState::Outdated;
    let files = pages(&[outdated]);
    assert!(files["index.html"].contains("Outdated correction"));
    assert!(model_pages(&files)[0].1.contains("Outdated correction"));

    let plain = pages(&[record("dz\\s\\c.p3d", Category::House, (6.0, 3.0))]);
    let index = &plain["index.html"];
    assert!(!index.contains("Corrected:") && !index.contains("Outdated correction"));
}

#[test]
fn excluded_models_are_in_their_own_list() {
    let mut out = record("dz\\s\\ruin.p3d", Category::House, (6.0, 3.0));
    out.building.as_mut().unwrap().excluded = true;
    let files = pages(&[record("dz\\s\\a.p3d", Category::House, (6.0, 3.0)), out]);
    assert!(!files["index.html"].contains("ruin.p3d"));
    let excluded = &files["g/excluded.html"];
    assert!(excluded.contains("ruin.p3d"));
    assert!(!excluded.contains("dz\\s\\a.p3d"));
    assert!(files["index.html"].contains("href=\"g/excluded.html\""));
    let page = model_pages(&files)
        .into_iter()
        .find(|(path, _)| path.contains("ruin"))
        .unwrap()
        .1;
    assert!(
        page.contains("A correction leaves this model out"),
        "{page}"
    );
}

#[test]
fn buildings_by_category_smallest_first_then_folders() {
    let mut wall = record(
        "dz\\Structures\\Walls\\wall.p3d",
        Category::Special,
        (6.0, 3.0),
    );
    wall.is_building = false;
    wall.building = None;
    let mut gate = record(
        "dz\\structures\\walls\\gate.p3d",
        Category::Special,
        (2.0, 1.0),
    );
    gate.is_building = false;
    let records = [
        wall,
        record("dz\\s\\big.p3d", Category::House, (9.0, 5.0)),
        record("dz\\s\\shed.p3d", Category::Shed, (2.0, 2.0)),
        gate,
        record("dz\\s\\small.p3d", Category::House, (4.0, 2.0)),
    ];
    let files = pages(&records);
    let index = &files["index.html"];
    assert!(index.contains("<h1>House</h1>"), "{index}");
    assert!(index.find("small.p3d").unwrap() < index.find("big.p3d").unwrap());
    let nav = index.split("<nav aria-label=\"Groups\"").nth(1).unwrap();
    let nav = nav.split("</nav>").next().unwrap();
    let house = nav.find("g/house.html").unwrap();
    let shed = nav.find("g/shed.html").unwrap();
    let folder = nav.find("dz\\structures</a>").unwrap();
    assert!(house < shed && shed < folder, "{nav}");
    let group = files
        .iter()
        .find(|(path, _)| path.starts_with("g/dir_"))
        .unwrap()
        .1;
    assert!(group.contains("wall.p3d") && group.contains("gate.p3d"));
    // two spellings of a folder are one group
    assert_eq!(count(group, ">dz\\structures\\walls</a>"), 1, "{group}");
}

#[test]
fn a_large_group_has_more_pages() {
    let records: Vec<ModelRecord> = (0..5)
        .map(|at| record(&format!("dz\\s\\h{at}.p3d"), Category::House, (6.0, 3.0)))
        .collect();
    let files = pages_with(options().with_per_page(2), &records);
    let shown = |path: &str| count(&files[path], "<li class=\"model\"");
    assert_eq!(shown("index.html"), 2);
    assert_eq!(shown("g/house.html"), 2);
    assert_eq!(shown("g/house-2.html"), 2);
    assert_eq!(shown("g/house-3.html"), 1);
    assert!(!files.contains_key("g/house-4.html"));
    assert!(files["g/house.html"].contains("href=\"../g/house-2.html\""));
    assert!(files["g/house-2.html"].contains("aria-current=\"page\""));
}

#[test]
fn hostile_names_are_escaped() {
    let hostile = "dz\\x\\a<script>alert(1)</script>\"'&\u{202e}\u{2028}.p3d";
    let mut bad = record(hostile, Category::House, (6.0, 3.0));
    bad.classes = vec![
        ClassUse::new("CfgVehicles/<img src=x onerror=a>", "<mod>")
            .with_placeable(true)
            .with_texts("</title><script>x</script>", "\u{2066}"),
    ];
    bad.problems = vec!["no <b>plan</b>".to_string()];
    bad.shape.as_mut().unwrap().memory_points = vec![("\"><i>".to_string(), vec![[0.0; 3]])];
    let mut folder = record("dz\\<y>\\\"z\\b.p3d", Category::Special, (6.0, 3.0));
    folder.is_building = false;
    let files = pages_with(
        PageOptions::new("<title>", "\"game\"").with_mods(vec!["<mod>".to_string()]),
        &[bad, folder],
    );
    for (path, text) in &files {
        for part in [
            "<script>alert",
            "<script>x",
            "</script><",
            "<img src=x",
            "<b>plan",
            "<i>",
            "<y>",
            "<mod>",
            "\u{202e}",
            "\u{2028}",
            "\u{2066}",
        ] {
            assert!(!text.contains(part), "{part:?} in {path}");
        }
    }
    let page = model_pages(&files)
        .into_iter()
        .find(|(path, _)| path.contains("alert"))
        .unwrap()
        .1;
    assert!(
        page.contains("&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#39;&amp;\\u{202e}"),
        "{page}"
    );
    let search = files
        .iter()
        .find(|(path, text)| path.ends_with(".js") && text.starts_with("window.models"))
        .unwrap()
        .1;
    assert!(!search.contains('<'), "{search}");
}

/// The values of all `href` and `src` attributes.
fn links(text: &str) -> Vec<&str> {
    ["href=\"", "src=\""]
        .iter()
        .flat_map(|start| text.split(start).skip(1))
        .map(|rest| rest.split('"').next().unwrap())
        .collect()
}

#[test]
fn all_links_are_relative_and_have_a_file() {
    let mut records: Vec<ModelRecord> = (0..3)
        .map(|at| record(&format!("dz\\s\\h{at}.p3d"), Category::House, (6.0, 3.0)))
        .collect();
    records[2].is_building = false;
    let mut files = pages_with(options().with_per_page(1), &records);
    // the caller copies the pictures
    for at in 0..6 {
        files.insert(format!("img/{at:040x}.webp"), String::new());
    }
    for (path, text) in files.iter().filter(|(path, _)| path.ends_with(".html")) {
        for link in links(text) {
            if let Some(anchor) = link.strip_prefix('#') {
                assert!(
                    text.contains(&format!("id=\"{anchor}\"")),
                    "{link} in {path}"
                );
                continue;
            }
            assert!(
                !link.starts_with('/') && !link.contains(':') && !link.contains('\\'),
                "{link} in {path}"
            );
            let mut parts: Vec<&str> = path.split('/').collect();
            parts.pop();
            for part in link.split('#').next().unwrap().split('/') {
                match part {
                    ".." => {
                        assert!(parts.pop().is_some(), "{link} in {path}");
                    }
                    part => parts.push(part),
                }
            }
            let target = parts.join("/");
            assert!(files.contains_key(&target), "{link} in {path}");
        }
    }
}

#[test]
fn nothing_loads_from_a_network() {
    let files = pages(&[record("dz\\s\\a.p3d", Category::House, (6.0, 3.0))]);
    for (path, text) in &files {
        let text = text.replace("http://www.w3.org/2000/svg", "");
        for part in [
            "http:",
            "https:",
            "src=\"//",
            "@import",
            "url(",
            "fetch(",
            "XMLHttpRequest",
        ] {
            assert!(!text.contains(part), "{part} in {path}");
        }
        assert!(
            !text.contains("/home/") && !text.contains("secret"),
            "{path}"
        );
    }
}

#[test]
fn there_is_no_inline_script_or_style() {
    let files = pages(&[record("dz\\s\\a.p3d", Category::House, (6.0, 3.0))]);
    for (path, text) in files.iter().filter(|(path, _)| path.ends_with(".html")) {
        assert!(!text.contains("<style"), "{path}");
        assert!(!text.contains(" style="), "{path}");
        assert_eq!(
            count(text, "<script"),
            count(text, "<script src="),
            "{path}"
        );
        for tag in text.split('<').skip(1) {
            let tag = tag.split('>').next().unwrap();
            assert!(
                !tag.split_whitespace()
                    .skip(1)
                    .any(|a| a.starts_with("on") && a.contains('=')),
                "<{tag}> in {path}"
            );
        }
    }
}

#[test]
fn a_missing_picture_says_not_drawn_yet() {
    let mut record = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    record.pictures.clear();
    record.picture_state = PictureState::Waiting;
    // a problem does not change that a picture only waits
    record.problems = vec!["something else".to_string()];
    let files = pages(&[record.clone()]);
    assert_eq!(count(&files["index.html"], "Not drawn yet"), 2);
    let page = model_pages(&files)[0].1;
    assert_eq!(count(page, "Not drawn yet"), 6);
    assert!(!page.contains("src=\"../img/"));
}

#[test]
fn a_missing_picture_or_plan_says_why() {
    let mut record = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    record.pictures.clear();
    record.plan = None;
    record.building = None;
    record.picture_state = PictureState::Failed;
    record.problems = vec!["the model cannot be read: damaged".to_string()];
    let files = pages(&[record.clone()]);
    for text in [
        &files["index.html"],
        files
            .values()
            .find(|t| t.contains("<h2>Pictures</h2>"))
            .unwrap(),
    ] {
        assert!(text.contains("No picture, see the problems"), "{text}");
        assert!(
            !text.contains("Not drawn yet") && !text.contains("No collision mesh"),
            "{text}"
        );
        assert!(text.contains("No plan, see the problems"), "{text}");
    }

    record.problems.clear();
    record.no_collision_mesh = true;
    record.picture_state = PictureState::NotAsked;
    let files = pages(&[record]);
    let page = model_pages(&files)[0].1;
    assert!(page.contains("No collision mesh"), "{page}");
    assert!(page.contains("No pictures in this sheet"), "{page}");
}

#[test]
fn values_have_their_origin_and_both_values() {
    let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let page = one_model_page(std::slice::from_ref(&house));
    for text in [
        "value + centre = value from the zero of the author",
        "From the zero of the author",
        "From the centre, as <code>model info</code> gives it",
        // the memory point (1.0, 1.5, -2.0) of the file with the centre (0, 2, 0)
        "(1.00, 3.50, -2.00)",
        "(1.00, 1.50, -2.00)",
        // the Roadway heights, all on one line
        "y = 2.45, 5.00 m",
        "y = 0.45, 3.00 m",
        "Positions in metres from the zero of the author",
        "H is from the lowest to the highest point of the mesh",
    ] {
        assert!(page.contains(text), "{text}: {page}");
    }
    // a model without a centre has one value
    let shape = house.shape.as_mut().unwrap();
    shape.center = None;
    let page = one_model_page(&[house]);
    assert!(!page.contains("From the centre"), "{page}");
    assert_eq!(count(&page, "(1.00, 1.50, -2.00)"), 1, "{page}");
}

#[test]
fn a_memory_selection_shows_every_one_of_its_points() {
    let house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let page = one_model_page(std::slice::from_ref(&house));
    // both points of the axis, from the zero of the author and from the centre
    assert!(
        page.contains("(1.00, 1.50, -2.00), (1.00, 0.50, -2.00)"),
        "{page}"
    );
    assert!(
        page.contains("(1.00, 3.50, -2.00), (1.00, 2.50, -2.00)"),
        "{page}"
    );
}

#[test]
fn a_memory_selection_with_many_points_says_what_it_leaves_out() {
    let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let many: Vec<[f32; 3]> = (0..25u16).map(|n| [f32::from(n), 0.0, 0.0]).collect();
    house.shape.as_mut().unwrap().memory_points = vec![("axis".to_string(), many)];
    let page = one_model_page(std::slice::from_ref(&house));
    // 20 points, then the number that the page leaves out, in both columns
    assert!(page.contains("(19.00, 0.00, 0.00) ... 5 more"), "{page}");
    assert!(page.contains("(19.00, 2.00, 0.00) ... 5 more"), "{page}");
    assert!(!page.contains("(20.00, 0.00, 0.00)"), "{page}");
    assert!(!page.contains("(20.00, 2.00, 0.00)"), "{page}");
}

fn numbers_of(page: &str) -> Vec<String> {
    let overlay = page.split("class=\"numbers\"").nth(1).unwrap();
    let overlay = overlay.split("</svg>").next().unwrap();
    overlay
        .split("</text>")
        .filter(|part| part.contains("<text"))
        .map(|part| part.rsplit('>').next().unwrap().to_string())
        .collect()
}

#[test]
fn door_numbers_do_not_hide_each_other() {
    let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let shape = &mut house.building.as_mut().unwrap().shape;
    shape.inner_doors.clear();
    let at = |x: f64, sill: f64| {
        let mut door = Entrance::new((x, -3.0), (0.0, -1.0), 1.2, EntranceKind::Door);
        door.sill = sill;
        door
    };
    // two storeys at one place, one far away
    shape.entrances = vec![at(0.0, 0.0), at(3.0, 0.0), at(0.0, 3.0)];
    let page = one_model_page(&[house]);
    assert_eq!(numbers_of(&page), ["1, 3", "2"]);
    labels_are_free(&page, &[(0.0, -3.0), (3.0, -3.0), (0.0, -3.0)]);
}

/// The boxes of the labels of the plan, as x, z, half the width and half the height in metres.
fn labels_of(page: &str) -> Vec<(f64, f64, f64, f64)> {
    let overlay = page.split("class=\"numbers\"").nth(1).unwrap();
    let overlay = overlay.split("</svg>").next().unwrap();
    overlay
        .split("<rect ")
        .skip(1)
        .map(|rect| {
            let value = |name: &str| -> f64 {
                let rest = rect.split(&format!("{name}=\"")).nth(1).unwrap();
                rest.split('"').next().unwrap().parse::<f64>().unwrap() / 100.0
            };
            let (w, h) = (value("width") / 2.0, value("height") / 2.0);
            (value("x") + w, -(value("y") + h), w, h)
        })
        .collect()
}

/// No label covers the middle of a door, and no two labels overlap.
fn labels_are_free(page: &str, doors: &[(f64, f64)]) {
    let labels = labels_of(page);
    for (at, &(x, z, w, h)) in labels.iter().enumerate() {
        for &(dx, dz) in doors {
            assert!(
                (x - dx).abs() >= w - 0.011 || (z - dz).abs() >= h - 0.011,
                "label {at} at {x},{z} covers the door at {dx},{dz}"
            );
        }
        for &(x2, z2, w2, h2) in labels.iter().skip(at + 1) {
            assert!(
                (x - x2).abs() >= w + w2 - 0.02 || (z - z2).abs() >= h + h2 - 0.02,
                "labels overlap at {x},{z} and {x2},{z2}"
            );
        }
    }
}

#[test]
fn an_outside_door_and_an_inner_door_keep_their_labels() {
    let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let shape = &mut house.building.as_mut().unwrap().shape;
    shape.entrances = vec![Entrance::new(
        (0.0, -3.0),
        (0.0, -1.0),
        1.2,
        EntranceKind::Door,
    )];
    shape.inner_doors = vec![InnerDoor::new((0.0, -1.5), (0.0, 1.0), 0.9, 0.0, 2.1)];
    let page = one_model_page(&[house]);
    assert_eq!(numbers_of(&page), ["1", "2"]);
    labels_are_free(&page, &[(0.0, -3.0), (0.0, -1.5)]);
}

#[test]
fn openings_in_a_row_keep_their_labels() {
    for step in [0.6, 1.0] {
        let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
        let shape = &mut house.building.as_mut().unwrap().shape;
        shape.inner_doors.clear();
        let doors: Vec<(f64, f64)> = (0..3).map(|at| (f64::from(at) * step, -3.0)).collect();
        shape.entrances = doors
            .iter()
            .map(|&at| Entrance::new(at, (0.0, -1.0), 0.5, EntranceKind::Opening))
            .collect();
        let page = one_model_page(&[house]);
        assert_eq!(numbers_of(&page), ["1", "2", "3"]);
        labels_are_free(&page, &doors);
    }
}

#[test]
fn a_model_without_values_names_no_origin() {
    let mut record = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    record.shape = None;
    record.measurement = None;
    record.whole = None;
    record.building = None;
    record.plan = None;
    record.places.clear();
    record.proxies.clear();
    let page = one_model_page(&[record]);
    assert!(!page.contains("zero of the author"), "{page}");
    assert!(
        !page.contains(">Size<") && !page.contains("H is from"),
        "{page}"
    );
}

#[test]
fn sizes_that_differ_much_are_marked() {
    let mut differs = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    // 12 m visible, 9 m of collision: 3 m and 25 %
    differs.measurement.as_mut().unwrap().collision =
        Some(Bounds::new([-4.5, -0.3, -2.9], [4.5, 5.7, 2.9]));
    let mut small = record("dz\\s\\b.p3d", Category::House, (6.0, 3.0));
    // 2 m of 12 m are less than 20 %
    small.measurement.as_mut().unwrap().collision =
        Some(Bounds::new([-5.0, -0.3, -2.9], [5.0, 5.7, 2.9]));
    let files = pages(&[differs, small]);
    assert!(files["index.html"].contains("<option value=\"differ\">sizes differ much</option>"));
    let search = files
        .values()
        .find(|t| t.starts_with("window.models"))
        .unwrap();
    let rows: Vec<Vec<String>> = serde_json::from_str(
        search
            .trim_start_matches("window.models = ")
            .trim_end()
            .trim_end_matches(';'),
    )
    .unwrap();
    assert!(
        rows[0][3].contains('d') && !rows[1][3].contains('d'),
        "{rows:?}"
    );
    let script = files.values().find(|t| t.contains("const wanted")).unwrap();
    assert!(script.contains("differ: \"d\""));
}

#[test]
fn the_search_reads_both_slashes_in_the_query_and_in_the_texts() {
    let files = pages(&[record("dz\\s\\a.p3d", Category::House, (6.0, 3.0))]);
    let script = files.values().find(|t| t.contains("const wanted")).unwrap();
    assert!(script.contains("plain(find.value)"), "{script}");
    assert!(script.contains("plain(`${path} ${classes}`)"), "{script}");
}

/// A record that is no building, with this visible size along x and z.
fn thing(model: &str, size: f32) -> ModelRecord {
    let mut record = record(model, Category::Special, (6.0, 3.0));
    record.is_building = false;
    record.building = None;
    record.measurement.as_mut().unwrap().visual =
        Some(Bounds::new([0.0, 0.0, 0.0], [size, 1.0, size]));
    record
}

#[test]
fn a_folder_is_sorted_by_the_visible_size() {
    let files = pages(&[
        thing("dz\\a\\b\\large.p3d", 9.0),
        thing("dz\\a\\b\\small.p3d", 1.0),
    ]);
    let index = &files["index.html"];
    assert!(
        index.find("small.p3d").unwrap() < index.find("large.p3d").unwrap(),
        "{index}"
    );
}

#[test]
fn folders_are_grouped_and_only_the_open_group_is_listed() {
    let files = pages(&[
        thing("dz\\gear\\tools\\a.p3d", 1.0),
        thing("dz\\gear\\food\\b.p3d", 1.0),
        thing("dz\\gear food\\x\\c.p3d", 1.0),
        thing("dz\\plants\\tree\\d.p3d", 1.0),
        thing("dz\\plants\\bush\\e.p3d", 1.0),
    ]);
    // the page of one folder of `dz\gear`
    let page = files
        .iter()
        .find(|(path, text)| path.starts_with("g/dir_") && text.contains("<h1>dz\\gear\\food</h1>"))
        .unwrap()
        .1;
    let nav = page.split("<nav aria-label=\"Groups\"").nth(1).unwrap();
    let nav = nav.split("</nav>").next().unwrap();
    assert!(
        nav.contains("<details open><summary>dz\\gear <b>2</b></summary>"),
        "{nav}"
    );
    assert!(
        nav.contains(">dz\\gear\\food<") && nav.contains(">dz\\gear\\tools<"),
        "{nav}"
    );
    assert_eq!(count(nav, "<details"), 1, "{nav}");
    assert!(nav.contains(">dz\\plants</a> <b>2</b>"), "{nav}");
    assert!(
        !nav.contains("plants\\tree") && !nav.contains("plants\\bush"),
        "{nav}"
    );
}

#[test]
fn the_two_pictures_of_a_card_stay_together() {
    let files = pages(&[record("dz\\s\\a.p3d", Category::House, (6.0, 3.0))]);
    let index = &files["index.html"];
    let shots = index.split("<div class=\"shots\">").nth(1).unwrap();
    let shots = shots.split("</div>").next().unwrap();
    assert_eq!(count(shots, "<figure class=\"shot\">"), 2, "{index}");
}

#[test]
fn a_building_that_cannot_be_entered_says_why() {
    let mut closed = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    closed.building.as_mut().unwrap().shape.enterable = false;
    let files = pages(&[closed]);
    assert!(
        files["index.html"]
            .contains("<strong>cannot be entered</strong>: no way in leads to a floor")
    );
}

#[test]
fn a_value_that_follows_from_a_correction_says_so() {
    let mut record = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let building = record.building.as_mut().unwrap();
    building.kind = Kind::new(Category::Shed, Style::Village, 1);
    building.computed.kind = Kind::new(Category::House, Style::Village, 2);
    building.correction = CorrectionState::Current;
    building.corrected = vec![Field::Category];
    let page = one_model_page(&[record]);
    assert!(page.contains("shed (corrected; computed: house)"), "{page}");
    assert!(
        page.contains("1 (follows from the corrected category; computed: 2)"),
        "{page}"
    );
}

#[test]
fn an_inner_door_above_the_cut_says_that_it_is_not_on_the_plan() {
    let house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let shown = one_model_page(std::slice::from_ref(&house));
    assert!(!shown.contains("not on the plan"), "{shown}");
    let files = pages_with(options().with_cut(2.5), &[house]);
    let page = model_pages(&files)[0].1;
    assert!(
        page.contains("<td>Inner door (not on the plan)</td>"),
        "{page}"
    );
    assert_eq!(numbers_of(page), ["1", "2"]);
    assert!(files["index.html"].contains("or 2.5&#160;m over the zero of a model without a floor"));
}

#[test]
fn the_plan_of_a_model_page_scrolls_with_the_keyboard() {
    let page = one_model_page(&[record("dz\\s\\a.p3d", Category::House, (6.0, 3.0))]);
    assert!(
        page.contains("<div class=\"scroll\" role=\"region\" aria-label=\"Plan\" tabindex=\"0\">"),
        "{page}"
    );
}

#[test]
fn long_lists_say_what_they_leave_out() {
    let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let shape = &mut house.building.as_mut().unwrap().shape;
    shape.inner_doors.clear();
    shape.entrances = (0..2003)
        .map(|at| {
            Entrance::new(
                (f64::from(at) * 5.0, 0.0),
                (0.0, -1.0),
                1.0,
                EntranceKind::Door,
            )
        })
        .collect();
    shape.outline = vec![(0.0, 0.0); 2001];
    let files = pages(&[house]);
    assert!(
        files["index.html"].contains("3 more are not on the page"),
        "door list"
    );
    let page = model_pages(&files)[0].1;
    assert!(page.contains("1 more are not on the page"), "outline");
}

#[test]
fn the_same_records_give_the_same_bytes() {
    let records = [
        record("dz\\s\\a.p3d", Category::House, (6.0, 3.0)),
        record("dz\\s\\b.p3d", Category::Shed, (2.0, 2.0)),
    ];
    assert_eq!(pages(&records), pages(&records));
    let reversed = [records[1].clone(), records[0].clone()];
    assert_eq!(pages(&records), pages(&reversed));
}

#[test]
fn a_sheet_without_models_has_a_first_page() {
    let files = pages(&[]);
    assert!(files["index.html"].contains("No models"));
}

#[test]
fn a_small_model_has_a_size_that_is_not_zero() {
    let files = pages(&[thing("dz\\a\\b\\pen.p3d", 0.04)]);
    assert!(files["index.html"].contains("0.04 \u{d7} 0.04 m, 1.00 m high"));
}

/// A building with these ways in and no inner door.
fn with_doors(at: &[(f64, f64)]) -> ModelRecord {
    let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    let shape = &mut house.building.as_mut().unwrap().shape;
    shape.inner_doors.clear();
    shape.entrances = at
        .iter()
        .map(|&at| Entrance::new(at, (0.0, -1.0), 0.5, EntranceKind::Opening))
        .collect();
    house
}

#[test]
fn a_plan_numbers_at_most_500_doors_and_says_so() {
    let row = |count: u32| -> Vec<(f64, f64)> {
        (0..count).map(|at| (f64::from(at) * 5.0, -3.0)).collect()
    };
    let sentence = "The plan numbers the first 500 doors.";
    let page = one_model_page(&[with_doors(&row(500))]);
    assert_eq!(numbers_of(&page).len(), 500);
    assert!(!page.contains(sentence));
    let page = one_model_page(&[with_doors(&row(501))]);
    assert_eq!(numbers_of(&page).len(), 500);
    assert!(page.contains(sentence));
}

#[test]
fn a_label_far_from_its_door_has_a_line_to_it() {
    let overlay = |page: &str| {
        let part = page.split("class=\"numbers\"").nth(1).unwrap();
        part.split("</svg>").next().unwrap().to_string()
    };
    let page = one_model_page(&[with_doors(&[(0.0, -3.0)])]);
    assert!(!overlay(&page).contains("<line "), "{page}");
    // a crowd of doors: some labels have to stand farther away
    let crowd: Vec<(f64, f64)> = (0..12).map(|at| (f64::from(at) * 0.6, -3.0)).collect();
    let drawn = overlay(&one_model_page(&[with_doors(&crowd)]));
    let labels = drawn.matches("<rect ").count();
    let lines: Vec<&str> = drawn.split("<line ").skip(1).collect();
    assert!(!lines.is_empty() && lines.len() < labels, "{drawn}");
    for line in lines {
        // it starts at its door
        let door = crowd
            .iter()
            .any(|(x, _)| line.starts_with(&format!("x1=\"{:.0}\" y1=\"300\"", x * 100.0)));
        assert!(door, "{line}");
    }
}

/// The bytes of all files of a sheet of these records.
fn bytes(options: PageOptions, records: &[ModelRecord]) -> usize {
    pages_with(options, records).values().map(String::len).sum()
}

/// A model of the folder `at` without values: a damaged one.
fn damaged(folder: &str) -> ModelRecord {
    ModelRecord::new(format!("{folder}\\a.p3d"))
}

/// Folders below one parent and folders that each have a parent of their own.
fn many_folders(count: usize) -> Vec<ModelRecord> {
    (0..count)
        .map(|at| match at % 2 {
            0 => damaged(&format!("dz\\one\\f{at:05}")),
            _ => damaged(&format!("dz\\p{at:05}\\x")),
        })
        .collect()
}

#[test]
fn the_output_grows_with_the_number_of_folders_and_pages() {
    let small = bytes(options(), &many_folders(1000));
    let large = bytes(options(), &many_folders(2000));
    assert!(large < small * 22 / 10, "{small} {large}");
    // one folder with many pages
    let one = |count: usize| {
        let records: Vec<ModelRecord> = (0..count)
            .map(|at| ModelRecord::new(format!("dz\\a\\b\\{at}.p3d")))
            .collect();
        bytes(options().with_per_page(1), &records)
    };
    let (small, large) = (one(1000), one(2000));
    assert!(large < small * 22 / 10, "{small} {large}");
}

/// The files that the links of `from` and of the pages behind them lead to.
fn reached(files: &BTreeMap<String, String>, from: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::from([from.to_string()]);
    let mut todo = vec![from.to_string()];
    while let Some(path) = todo.pop() {
        for link in links(&files[&path]) {
            let link = match link.strip_prefix("../") {
                Some(below) => below,
                None => link,
            };
            if link.ends_with(".html") && found.insert(link.to_string()) {
                assert!(files.contains_key(link), "{path}: {link}");
                todo.push(link.to_string());
            }
        }
    }
    found
}

#[test]
fn each_page_of_many_folders_is_reached_by_links() {
    let mut records = many_folders(900);
    records.extend((0..30).map(|at| ModelRecord::new(format!("dz\\one\\many\\{at}.p3d"))));
    let files = pages_with(options().with_per_page(1), &records);
    let found = reached(&files, "index.html");
    let missing: Vec<&String> = files
        .keys()
        .filter(|path| path.ends_with(".html") && !found.contains(*path))
        .collect();
    assert!(
        missing.is_empty(),
        "{} {:?}",
        missing.len(),
        &missing[..missing.len().min(5)]
    );
    for (path, text) in files.iter().filter(|(path, _)| path.starts_with("g/")) {
        let nav = text.split("<nav aria-label=\"Groups\"").nth(1).unwrap();
        let nav = nav.split("</nav>").next().unwrap();
        assert!(
            count(nav, "g/dir_") <= 200,
            "{path}: {}",
            count(nav, "g/dir_")
        );
    }
    assert!(
        files
            .values()
            .any(|text| text.contains("more folders after"))
    );
    assert!(
        files
            .values()
            .any(|text| text.contains("more folders before"))
    );
    // a sheet with few folders has no list of the folders
    let few = pages(&many_folders(200));
    assert!(!few.keys().any(|path| path.starts_with("g/folders")));
    assert!(!few.values().any(|text| text.contains("more folders")));
}

#[test]
fn long_texts_of_the_config_are_cut_and_say_so() {
    let mut house = record("dz\\s\\a.p3d", Category::House, (6.0, 3.0));
    house.classes = vec![
        ClassUse::new("CfgVehicles/Land_House", "vanilla")
            .with_placeable(true)
            .with_texts("n".repeat(100_000), "d".repeat(100_000)),
    ];
    let files = pages(&[house]);
    for (path, text) in &files {
        assert!(!text.contains(&"n".repeat(501)), "{path}");
        assert!(!text.contains(&"d".repeat(501)), "{path}");
    }
    let page = model_pages(&files)[0].1;
    assert!(page.contains(&format!("{} (cut)", "d".repeat(500))), "cut");
    let long = format!("dz\\a\\{}\\m.p3d", "f".repeat(5000));
    let files = pages(&[ModelRecord::new(long)]);
    let nav = files["index.html"]
        .split("<nav aria-label=\"Groups\"")
        .nth(1)
        .unwrap();
    let nav = nav.split("</nav>").next().unwrap();
    assert!(!nav.contains(&"f".repeat(200)), "{nav}");
}

#[test]
fn two_models_with_one_name_both_have_a_page() {
    // the names of the pages are those of the paths in lower case
    let records = [
        record("dz\\a\\House.p3d", Category::House, (6.0, 3.0)),
        record("dz\\a\\house.p3d", Category::House, (6.0, 3.0)),
    ];
    let files = pages(&records);
    let found = model_pages(&files);
    assert_eq!(found.len(), 2);
    for (path, _) in found {
        assert!(
            files["index.html"].contains(&format!("href=\"{path}\"")),
            "{path}"
        );
    }
    assert_eq!(pages(&records), files);
}
