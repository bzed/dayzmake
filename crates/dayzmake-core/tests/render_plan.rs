//! Floor plans as pictures (feature `render`).
#![cfg(feature = "render")]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "helpers of the tests"
)]

use std::path::Path;

use dayzmake_core::building::{Mesh, Meshes, building_shape};
use dayzmake_core::image::{self, RgbaImage};
use dayzmake_core::plan::{Mark, MarkKind, Plan, PlanOptions, marks_of};
use dayzmake_core::render::{RenderOptions, Theme, Turn, View, render_plan};

#[path = "support/house.rs"]
mod support;
use support::{collision, house, wall};

const LIGHT: [u8; 4] = [0xfb, 0xfd, 0xfd, 255];
const DARK: [u8; 4] = [0x26, 0x32, 0x37, 255];

fn empty() -> Meshes {
    Meshes::new(Mesh::default(), None, 0.0)
}

/// Only the cut walls.
fn walls_only() -> PlanOptions {
    PlanOptions::default()
        .without_floors()
        .without_edges()
        .without_rect()
        .without_zero()
        .without_marks()
}

fn marks_plan(marks: &[Mark]) -> Plan {
    let options = PlanOptions::default().without_zero();
    Plan::new(&empty(), None, marks, &options).unwrap()
}

fn mark(at: (f64, f64), dir: (f64, f64), kind: MarkKind) -> Mark {
    Mark::new(at, dir, 2.0, 0.25, kind)
}

/// Square pictures of the plan alone.
fn options(side: u32) -> RenderOptions {
    RenderOptions::new(side, side, None).without_decorations()
}

fn draw(plan: &Plan, options: &RenderOptions) -> RgbaImage {
    render_plan(plan, options).expect("the plan draws")
}

/// The colour that the SVG of the plan gives a property of this selector, in the light theme.
fn svg_colour(selector: &str, property: &str) -> [u8; 4] {
    let svg = marks_plan(&[]).to_svg();
    let rules = svg.lines().filter(|line| {
        line.split('{')
            .next()
            .unwrap()
            .split(", ")
            .any(|s| s.trim() == selector)
    });
    let value = rules
        .filter_map(|rule| rule.split_once(&format!(" {property}: #")))
        .map(|(_, after)| u32::from_str_radix(&after[..6], 16).unwrap())
        .next()
        .expect("the property is in the style");
    let [_, r, g, b] = value.to_be_bytes();
    [r, g, b, 255]
}

/// The box `[x0, y0, x1, y1]` (inclusive) of the pixels that pass the test.
fn bbox(picture: &RgbaImage, wanted: impl Fn([u8; 4]) -> bool) -> [u32; 4] {
    let mut found: Option<[u32; 4]> = None;
    for (x, y, pixel) in picture.enumerate_pixels() {
        if wanted(pixel.0) {
            let b = found.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    found.expect("some pixels")
}

fn count(picture: &RgbaImage, colour: [u8; 4]) -> usize {
    picture.pixels().filter(|p| p.0 == colour).count()
}

#[test]
fn the_plan_fits_and_keeps_its_proportions() {
    let walls = [
        wall(-4.9, -2.4, 4.9, -2.4),
        wall(-4.9, 2.4, 4.9, 2.4),
        wall(-4.9, -2.4, -4.9, 2.4),
        wall(4.9, -2.4, 4.9, 2.4),
    ];
    let meshes = Meshes::new(collision(&walls, &[]), None, 0.0);
    let plan = Plan::new(&meshes, None, &[], &walls_only()).unwrap();
    // the walls are 10 m x 5 m, the plan 15 m x 10 m
    let dark = |p: [u8; 4]| p[0] < 0xc0;

    let [x0, y0, x1, y1] = bbox(&draw(&plan, &options(400)), dark);
    let (width, height) = (f64::from(x1 - x0 + 1), f64::from(y1 - y0 + 1));
    assert!((width - 400.0 * 10.0 / 15.0).abs() <= 2.0, "{width}");
    assert!((width / height - 2.0).abs() < 0.03, "{width} x {height}");
    assert!(x0.abs_diff(399 - x1) <= 1 && y0.abs_diff(399 - y1) <= 1);

    // a wide picture: the height limits the scale
    let [x0, y0, x1, y1] = bbox(
        &draw(
            &plan,
            &RenderOptions::new(800, 200, None).without_decorations(),
        ),
        dark,
    );
    let (width, height) = (f64::from(x1 - x0 + 1), f64::from(y1 - y0 + 1));
    assert!((height - 100.0).abs() <= 2.0, "{height}");
    assert!((width / height - 2.0).abs() < 0.05, "{width} x {height}");
    assert!(x0.abs_diff(799 - x1) <= 1);

    // the bar of 10 m has the scale of the walls
    let picture = draw(&plan, &RenderOptions::new(400, 400, None));
    let house = bbox(&picture, |p| p[0] < 0xc0);
    let ink = svg_colour(".plan .walls", "stroke");
    let longest = (house[1]..400)
        .rev()
        .map(|y| {
            (0..400)
                .filter(|&x| picture.get_pixel(x, y).0 == ink)
                .count()
        })
        .take(60)
        .max()
        .unwrap();
    assert!(
        (f64::from(u32::try_from(longest).unwrap()) - 400.0 * 10.0 / 15.0).abs() <= 3.0,
        "{longest}"
    );
}

#[test]
fn north_is_up_and_east_is_right() {
    let plan = marks_plan(&[
        mark((0.0, 5.0), (0.0, 1.0), MarkKind::Door),
        mark((5.0, 0.0), (1.0, 0.0), MarkKind::Opening),
    ]);
    let picture = draw(&plan, &options(400));
    let door = svg_colour(".plan .door .bar", "stroke");
    let opening = svg_colour(".plan .opening .bar", "stroke");

    let [x0, y0, x1, y1] = bbox(&picture, |p| p == door);
    let [u0, v0, u1, v1] = bbox(&picture, |p| p == opening);
    // the door is north of the opening and west of it
    assert!(y1 < v0, "{y0} {y1} {v0} {v1}");
    assert!(x1 < u0, "{x0} {x1} {u0} {u1}");
    // the arrows point out: up from the door, right from the opening
    assert!(y1 - y0 > 20 && u1 - u0 > 20);
}

#[test]
fn themes_and_background() {
    let plan = marks_plan(&[mark((0.0, 0.0), (0.0, -1.0), MarkKind::Door)]);
    let door = svg_colour(".plan .door .bar", "stroke");

    let light = draw(&plan, &options(256));
    assert_eq!(light.get_pixel(0, 0).0, LIGHT);
    assert!(count(&light, door) > 50);
    let dark = draw(&plan, &options(256).with_theme(Theme::Dark));
    assert_eq!(dark.get_pixel(0, 0).0, DARK);
    assert!(count(&dark, [0x6c, 0xb8, 0xff, 255]) > 50);
    assert_eq!(count(&dark, door), 0);
    let own = draw(&plan, &options(256).with_background([1, 2, 3, 255]));
    assert_eq!(own.get_pixel(0, 0).0, [1, 2, 3, 255]);
    let clear = draw(&plan, &options(256).with_background([0, 0, 0, 0]));
    assert_eq!(clear.get_pixel(0, 0).0, [0, 0, 0, 0]);
    assert!(count(&clear, door) > 50);
    // an edge pixel on a clear page has the colour of the object, without a rim
    assert!(
        clear
            .pixels()
            .filter(|p| p.0[3] > 0 && p.0[3] < 255)
            .all(|p| p.0[..3] != [0, 0, 0])
    );
}

#[test]
fn the_three_marks_differ_in_form() {
    let of = |kind| {
        draw(
            &marks_plan(&[mark((0.0, 0.0), (0.0, -1.0), kind)]),
            &options(400),
        )
    };
    let (door, opening, inner) = (
        of(MarkKind::Door),
        of(MarkKind::Opening),
        of(MarkKind::InnerDoor),
    );
    let door_ink = svg_colour(".plan .door .bar", "stroke");
    let opening_ink = svg_colour(".plan .opening .bar", "stroke");
    let inner_ink = svg_colour(".plan .inner .bar", "stroke");

    // the bar is at the middle of the west half; the runs of its colour along the row
    let [x0, y0, x1, _] = bbox(&door, |p| p == door_ink);
    let runs = |picture: &RgbaImage, ink: [u8; 4]| {
        let row = y0 + 2;
        let mut runs = 0;
        let mut inside = false;
        for x in x0..=x1 {
            let here = picture.get_pixel(x, row).0 == ink;
            runs += usize::from(here && !inside);
            inside = here;
        }
        runs
    };
    assert_eq!(runs(&door, door_ink), 1);
    assert!(runs(&opening, opening_ink) > 2);

    // the middle of the head: filled for the door, the ground for the opening
    let (w, h) = (door.width(), door.height());
    let head = |picture: &RgbaImage, ink| {
        picture
            .enumerate_pixels()
            .filter(|(x, y, p)| x.abs_diff(w / 2) < 3 && *y > h / 2 + 10 && p.0 == ink)
            .count()
    };
    assert!(head(&door, door_ink) > 3 * head(&opening, opening_ink));

    // the inner door has no arrow and no text, and a tick across each end
    let [_, top, _, bottom] = bbox(&inner, |p| p == inner_ink);
    let [_, door_top, _, door_bottom] = bbox(&door, |p| p == door_ink);
    assert!(bottom - top < (door_bottom - door_top) / 2);
    assert!(
        f64::from(bottom - top) > 0.6 * 400.0 / 7.0,
        "{}",
        bottom - top
    );
}

#[test]
fn layers_that_are_off_are_not_drawn() {
    let shape = building_shape(&house()).unwrap().unwrap();
    let options_off = PlanOptions::default()
        .without_floors()
        .without_edges()
        .without_walls()
        .without_rect()
        .without_zero()
        .without_marks();
    let marks = marks_of(&shape, options_off.cut);
    let plan = Plan::new(&house(), Some(&shape.rect), &marks, &options_off).unwrap();
    assert_eq!(count(&draw(&plan, &options(128)), LIGHT), 128 * 128);
}

#[test]
fn a_turn_is_an_error() {
    let plan = marks_plan(&[]);
    let turned = options(256).with_turn(Turn::from_degrees(90.0).unwrap());
    assert!(render_plan(&plan, &turned).is_err());
    for view in [View::Front, View::Side, View::Top, View::Angled] {
        assert!(render_plan(&plan, &RenderOptions::new(256, 256, Some(view))).is_err());
    }
    assert!(render_plan(&plan, &options(32)).is_err());
    assert!(render_plan(&plan, &options(5000)).is_err());
}

#[test]
fn a_plan_with_too_much_to_draw_is_an_error() {
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for i in 0..20_000_u16 {
        let x = f32::from(i) * 0.02;
        let first = u32::from(i) * 3;
        positions.extend([[x, 0.0, 0.0], [400.0 - x, 0.0, 400.0], [x, 0.0, 400.0]]);
        triangles.push([first, first + 1, first + 2]);
    }
    let meshes = Meshes::new(Mesh::new(positions, triangles, Vec::new()), None, 0.0);
    let plan = Plan::new(&meshes, None, &[], &PlanOptions::default()).unwrap();
    let error = render_plan(&plan, &options(4096)).unwrap_err();
    assert!(error.to_string().contains("too much"), "{error}");
}

/// The house with its porch, its floor upstairs, a window and an inner door.
fn house_plan() -> Plan {
    let meshes = house();
    let shape = building_shape(&meshes).unwrap().unwrap();
    let options = PlanOptions::default();
    let mut marks = marks_of(&shape, options.cut);
    marks.push(Mark::new(
        (5.0, 0.0),
        (1.0, 0.0),
        1.8,
        1.0,
        MarkKind::Opening,
    ));
    Plan::new(&meshes, Some(&shape.rect), &marks, &options).unwrap()
}

fn golden(name: &str, picture: &RgbaImage) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/render")
        .join(name);
    let expected = image::open(&path).expect("the golden picture").to_rgba8();
    assert_eq!(expected.dimensions(), picture.dimensions());
    let wrong = expected
        .pixels()
        .zip(picture.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(wrong, 0, "{name}: {wrong} pixels differ");
}

#[test]
fn golden_plan_of_a_house() {
    golden(
        "plan_house.png",
        &draw(&house_plan(), &RenderOptions::new(512, 512, None)),
    );
}
