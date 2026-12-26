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
use dayzmake_core::sheet::{ClassUse, ModelRecord, Picture, Place, ProxyUse, Shot};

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
    shape_of_model.memory_points = vec![("door1_axis".to_string(), [1.0, 1.5, -2.0])];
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
    files.extend(pages.finish().unwrap());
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
        assert_eq!(hash.len(), 10, "{name}");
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
        index.contains("12.0 \u{d7} 6.0 m, 6.1 m high, 1 storey"),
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
        "Height",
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
    let folder = nav.find("dz\\structures\\walls<").unwrap();
    assert!(house < shed && shed < folder, "{nav}");
    // two spellings of a folder are one group
    assert_eq!(count(nav, "walls<"), 1, "{nav}");
    let group = files
        .iter()
        .find(|(path, _)| path.starts_with("g/dir_"))
        .unwrap()
        .1;
    assert!(group.contains("wall.p3d") && group.contains("gate.p3d"));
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
    bad.shape.as_mut().unwrap().memory_points = vec![("\"><i>".to_string(), [0.0; 3])];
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
    let files = pages(&[record.clone()]);
    assert_eq!(count(&files["index.html"], "Not drawn yet"), 2);
    let page = model_pages(&files)[0].1;
    assert_eq!(count(page, "Not drawn yet"), 6);
    assert!(!page.contains("src=\"../img/"));

    record.plan = None;
    record.building = None;
    record.problems = vec!["no plan: the model has no Geometry LOD".to_string()];
    let files = pages(&[record]);
    let page = model_pages(&files)[0].1;
    assert!(page.contains("No collision mesh"), "{page}");
    assert!(page.contains("no plan: the model has no Geometry LOD"));
    assert!(page.contains("No picture"));
}

#[test]
fn the_same_records_give_the_same_bytes() {
    let records = [
        record("dz\\s\\a.p3d", Category::House, (6.0, 3.0)),
        record("dz\\s\\b.p3d", Category::Shed, (2.0, 2.0)),
    ];
    assert_eq!(pages(&records), pages(&records));
}

#[test]
fn a_sheet_without_models_has_a_first_page() {
    let files = pages(&[]);
    assert!(files["index.html"].contains("No models"));
}
