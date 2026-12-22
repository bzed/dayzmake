//! Tests of the model renderer.
#![cfg(feature = "render")]
#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::manual_assert_eq,
    clippy::assert_is_empty,
    reason = "helpers fail the test; assert_eq! would print whole pictures"
)]

use std::path::Path;

use dayzmake_core::image::{self, Rgba, RgbaImage};
use dayzmake_core::render::{MAX_TRIANGLES, RenderOptions, Scene, Surface, Triangle, View, render};

const RED: [u8; 4] = [230, 20, 20, 255];
const GREEN: [u8; 4] = [20, 200, 20, 255];
const BLUE: [u8; 4] = [20, 40, 230, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// A quad from four corners (in order round the quad), with uv (0,0) at the first corner,
/// (s,0) at the second, (s,s) at the third and (0,s) at the fourth.
fn quad(corners: [[f32; 3]; 4], normal: [f32; 3], scale: f32, surface: usize) -> [Triangle; 2] {
    let uv = [[0.0, 0.0], [scale, 0.0], [scale, scale], [0.0, scale]];
    let [a, b, c, d] = corners;
    [
        Triangle::new([a, b, c], [normal; 3], [uv[0], uv[1], uv[2]], surface),
        Triangle::new([a, c, d], [normal; 3], [uv[0], uv[2], uv[3]], surface),
    ]
}

/// An upright quad in the plane z, seen by the front view.
fn wall(x: [f32; 2], y: [f32; 2], z: f32, surface: usize) -> [Triangle; 2] {
    quad(
        [
            [x[0], y[1], z],
            [x[1], y[1], z],
            [x[1], y[0], z],
            [x[0], y[0], z],
        ],
        [0.0, 0.0, -1.0],
        1.0,
        surface,
    )
}

/// The six faces of a box.
fn cuboid(lo: [f32; 3], hi: [f32; 3], surface: usize) -> Vec<Triangle> {
    // The corner `n` has the bits x, y, z: set for the high end.
    let corner = |n: usize| {
        [0, 1, 2].map(|axis| {
            if n & (1 << axis) == 0 {
                lo[axis]
            } else {
                hi[axis]
            }
        })
    };
    let faces = [
        ([2, 3, 1, 0], [0.0, 0.0, -1.0]),
        ([7, 6, 4, 5], [0.0, 0.0, 1.0]),
        ([6, 2, 0, 4], [-1.0, 0.0, 0.0]),
        ([3, 7, 5, 1], [1.0, 0.0, 0.0]),
        ([6, 7, 3, 2], [0.0, 1.0, 0.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
    ];
    faces
        .into_iter()
        .flat_map(|(face, normal)| quad(face.map(corner), normal, 1.0, surface))
        .collect()
}

fn colours(list: &[[u8; 4]]) -> Vec<Surface> {
    list.iter().map(|&c| Surface::Colour(c)).collect()
}

fn draw(scene: &Scene, width: u32, view: Option<View>) -> RgbaImage {
    render(scene, &RenderOptions::new(width, width, view)).expect("the scene draws")
}

/// Which of red, green or blue dominates a pixel; `None` for the greys of the page.
fn hue(pixel: Rgba<u8>) -> Option<usize> {
    let [r, g, b, _] = pixel.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max - min < 60 {
        return None;
    }
    [r, g, b].iter().position(|&c| c == max)
}

/// The box `[x0, y0, x1, y1]` (inclusive) of the pixels of one hue inside a region.
fn bbox_in(picture: &RgbaImage, wanted: usize, region: [u32; 4]) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for (x, y, pixel) in picture.enumerate_pixels() {
        let inside = x >= region[0] && y >= region[1] && x < region[2] && y < region[3];
        if inside && hue(*pixel) == Some(wanted) {
            let b = found.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    found
}

fn bbox(picture: &RgbaImage, wanted: usize) -> Option<[u32; 4]> {
    bbox_in(picture, wanted, [0, 0, picture.width(), picture.height()])
}

fn centre(b: [u32; 4]) -> (u32, u32) {
    (u32::midpoint(b[0], b[2]), u32::midpoint(b[1], b[3]))
}

/// The pixel at `across` and `down` eighths of the box.
fn at(picture: &RgbaImage, b: [u32; 4], across: u32, down: u32) -> Rgba<u8> {
    let x = b[0] + (b[2] - b[0]) * across / 8;
    let y = b[1] + (b[3] - b[1]) * down / 8;
    *picture.get_pixel(x, y)
}

#[test]
fn the_nearer_triangle_wins() {
    // Front looks along +z, so the smaller z is nearer.
    let near = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0);
    let far = wall([0.0, 1.0], [0.0, 1.0], 1.0, 1);
    for triangles in [[near, far], [far, near]] {
        let scene = Scene::new(triangles.concat(), colours(&[RED, BLUE]));
        let picture = draw(&scene, 128, Some(View::Front));
        assert_eq!(hue(*picture.get_pixel(64, 64)), Some(0));
        assert_eq!(bbox(&picture, 2), None);
    }
}

#[test]
fn equal_depth_goes_to_the_first_triangle() {
    let red = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0);
    let blue = wall([0.0, 1.0], [0.0, 1.0], 0.0, 1);
    let scene = Scene::new([red, blue].concat(), colours(&[RED, BLUE]));
    let picture = draw(&scene, 128, Some(View::Front));
    assert_eq!(bbox(&picture, 2), None);
    assert!(bbox(&picture, 0).is_some());
}

#[test]
fn shared_edges_leave_no_holes() {
    let scene = Scene::new(
        wall([0.0, 1.3], [0.0, 0.7], 0.0, 0).to_vec(),
        colours(&[RED]),
    );
    let picture = draw(&scene, 333, Some(View::Front));
    let b = bbox(&picture, 0).expect("the wall is drawn");
    for y in b[1] + 1..b[3] {
        for x in b[0] + 1..b[2] {
            assert_eq!(hue(*picture.get_pixel(x, y)), Some(0), "hole at {x},{y}");
        }
    }
}

fn four_texels() -> Surface {
    let mut texture = RgbaImage::new(2, 2);
    texture.put_pixel(0, 0, Rgba(RED));
    texture.put_pixel(1, 0, Rgba(GREEN));
    texture.put_pixel(0, 1, Rgba(BLUE));
    texture.put_pixel(1, 1, Rgba(WHITE));
    Surface::Texture(texture)
}

fn textured_wall(offset: f32) -> Scene {
    let mut triangles = quad(
        [
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
        ],
        [0.0, 0.0, -1.0],
        2.0,
        0,
    );
    for triangle in &mut triangles {
        for uv in &mut triangle.uvs {
            uv[0] += offset;
            uv[1] += offset;
        }
    }
    Scene::new(triangles.to_vec(), vec![four_texels()])
}

#[test]
fn uvs_repeat_and_v_points_down() {
    let picture = draw(&textured_wall(0.0), 256, Some(View::Front));
    // uv 0..2 repeats the 2 x 2 texture twice: the texel centres are at 1/8, 3/8, 5/8 and 7/8.
    let b = [bbox(&picture, 0), bbox(&picture, 1), bbox(&picture, 2)]
        .into_iter()
        .flatten()
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
        .expect("the wall is drawn");
    for (column, row) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
        assert_eq!(hue(at(&picture, b, column + 1, row + 1)), Some(0));
        assert_eq!(hue(at(&picture, b, column + 3, row + 1)), Some(1));
        assert_eq!(hue(at(&picture, b, column + 1, row + 3)), Some(2));
        assert_eq!(hue(at(&picture, b, column + 3, row + 3)), None);
    }
    for offset in [-3.0, 100_000.0, -100_000.0] {
        let shifted = draw(&textured_wall(offset), 256, Some(View::Front));
        assert!(shifted == picture, "offset {offset} changes the picture");
    }
}

#[test]
fn huge_uvs_do_not_panic() {
    for offset in [1e30, -1e30, f32::MAX, f32::MIN] {
        draw(&textured_wall(offset), 64, Some(View::Front));
    }
}

#[test]
fn alpha_below_half_is_not_drawn() {
    let wall = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0).to_vec();
    let under = Scene::new(wall.clone(), colours(&[[230, 20, 20, 127]]));
    assert_eq!(bbox(&draw(&under, 128, Some(View::Front)), 0), None);
    let half = Scene::new(wall.clone(), colours(&[[230, 20, 20, 128]]));
    assert!(bbox(&draw(&half, 128, Some(View::Front)), 0).is_some());

    // A cut-out: the right half of the texture is clear and shows the wall behind it.
    let mut texture = RgbaImage::from_pixel(8, 8, Rgba(RED));
    for y in 0..8 {
        for x in 4..8 {
            texture.put_pixel(x, y, Rgba([230, 20, 20, 0]));
        }
    }
    let behind = self::wall([0.0, 1.0], [0.0, 1.0], 1.0, 1);
    let scene = Scene::new(
        [wall, behind.to_vec()].concat(),
        vec![Surface::Texture(texture), Surface::Colour(BLUE)],
    );
    let picture = draw(&scene, 128, Some(View::Front));
    let red = bbox(&picture, 0).expect("the left half is red");
    let blue = bbox(&picture, 2).expect("the right half is blue");
    assert!(red[2] <= blue[0] + 2, "{red:?} {blue:?}");
}

#[test]
fn both_sides_are_drawn() {
    let [a, b] = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0);
    let turned = |t: Triangle| {
        let [first, second, third] = t.positions;
        Triangle::new(
            [first, third, second],
            [[0.0, 0.0, 1.0]; 3],
            t.uvs,
            t.surface,
        )
    };
    let as_is = draw(
        &Scene::new(vec![a, b], colours(&[RED])),
        128,
        Some(View::Front),
    );
    let back = draw(
        &Scene::new(vec![turned(a), turned(b)], colours(&[RED])),
        128,
        Some(View::Front),
    );
    assert_eq!(hue(*as_is.get_pixel(64, 64)), Some(0));
    assert!(as_is == back);
}

#[test]
fn normals_need_no_unit_length() {
    let [a, b] = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0);
    let with = |normal: [f32; 3]| {
        let triangles = [a, b]
            .map(|t| Triangle::new(t.positions, [normal; 3], t.uvs, t.surface))
            .to_vec();
        draw(
            &Scene::new(triangles, colours(&[RED])),
            128,
            Some(View::Front),
        )
    };
    let unit = with([0.0, 0.0, -1.0]);
    assert!(with([0.0, 0.0, -250.0]) == unit);
    assert!(with([0.0, 0.0, -1e38]) == unit);
    // A normal that is zero or not finite gives the face normal.
    assert!(with([0.0; 3]) == unit);
    assert!(with([f32::NAN, 0.0, 0.0]) == unit);
    assert!(with([f32::INFINITY; 3]) == unit);
}

/// Three cubes: red towards +x, green towards +y, blue towards +z, from the origin.
fn compass() -> Scene {
    let cube = |c: [f32; 3], s| {
        cuboid(
            [c[0] - 0.2, c[1] - 0.2, c[2] - 0.2],
            [c[0] + 0.2, c[1] + 0.2, c[2] + 0.2],
            s,
        )
    };
    let mut triangles = cube([2.0, 0.0, 0.0], 0);
    triangles.extend(cube([0.0, 2.0, 0.0], 1));
    triangles.extend(cube([0.0, 0.0, 2.0], 2));
    Scene::new(triangles, colours(&[RED, GREEN, BLUE]))
}

#[test]
fn the_views_look_the_right_way() {
    let places = |view| {
        let picture = draw(&compass(), 256, Some(view));
        [0, 1, 2].map(|c| centre(bbox(&picture, c).expect("each cube is visible")))
    };
    // Front, along +z: +x is right, +y is up.
    let [x, y, z] = places(View::Front);
    assert!(x.0 > y.0 + 40 && x.0 > z.0 + 40, "{x:?} {y:?} {z:?}");
    assert!(y.1 + 40 < x.1 && y.1 + 40 < z.1);
    // Side, along +x: +z is left, +y is up.
    let [x, y, z] = places(View::Side);
    assert!(z.0 + 40 < x.0 && z.0 + 40 < y.0, "{x:?} {y:?} {z:?}");
    assert!(y.1 + 40 < x.1 && y.1 + 40 < z.1);
    // Top, along -y: +x is right, +z is up.
    let [x, y, z] = places(View::Top);
    assert!(x.0 > y.0 + 40 && x.0 > z.0 + 40, "{x:?} {y:?} {z:?}");
    assert!(z.1 + 40 < x.1 && z.1 + 40 < y.1);
    // Angled: +x goes right and away, +z goes left and away, +y goes up.
    let [x, y, z] = places(View::Angled);
    assert!(x.0 > y.0 + 30 && z.0 + 30 < y.0, "{x:?} {y:?} {z:?}");
    assert!(y.1 + 30 < x.1 && y.1 + 30 < z.1);
}

#[test]
fn front_side_and_top_share_one_scale() {
    let scene = Scene::new(cuboid([0.0; 3], [2.0, 1.0, 4.0], 0), colours(&[RED]));
    let picture = draw(&scene, 800, None);
    let size = |region| {
        let b = bbox_in(&picture, 0, region).expect("the box is drawn");
        (f64::from(b[2] - b[0] + 1), f64::from(b[3] - b[1] + 1))
    };
    let front = size([0, 0, 400, 400]);
    let from_side = size([400, 0, 800, 400]);
    let top = size([0, 400, 400, 800]);
    let near = |a: f64, b: f64| assert!((a - b).abs() <= 1.0, "{a} {b}");
    near(from_side.0 / 2.0, front.0);
    near(top.0, front.0);
    near(top.1 / 4.0, front.1);
    near(from_side.1, front.1);
    // The angled view has its own scale and stays in its cell.
    let angled = bbox_in(&picture, 0, [400, 400, 800, 800]).expect("the box is drawn");
    assert!(angled[0] > 400 && angled[1] > 400 && angled[2] < 799 && angled[3] < 799);
}

const GROUND: [u8; 4] = [160, 82, 20, 255];

fn ground_rows(picture: &RgbaImage) -> Vec<u32> {
    (0..picture.height())
        .filter(|&y| {
            (0..picture.width())
                .filter(|&x| picture.get_pixel(x, y).0 == GROUND)
                .count()
                > picture.width() as usize / 2
        })
        .collect()
}

#[test]
fn the_ground_line_is_at_the_authors_zero() {
    for (low, ground) in [(0.5, 0.0), (-3.0, 0.0), (1.0, 2.0)] {
        let mut scene = Scene::new(
            cuboid([0.0, low, 0.0], [2.0, low + 1.0, 2.0], 0),
            colours(&[BLUE]),
        );
        scene.ground = Some(ground);
        for view in [View::Front, View::Side] {
            let picture = draw(&scene, 400, Some(view));
            let rows = ground_rows(&picture);
            assert!(!rows.is_empty() && rows.len() <= 3, "{rows:?}");
            let b = bbox(&picture, 2).expect("the box is drawn");
            // The box is 2 m wide: that gives the pixels of one metre.
            let metre = f64::from(b[2] - b[0] + 1) / 2.0;
            // The line can hide a row of the box, so measure from the top.
            let expected = f64::from(b[1]) + f64::from(low + 1.0 - ground) * metre;
            assert!(
                (f64::from(rows[rows.len() / 2]) - expected).abs() <= 2.0,
                "{rows:?} {expected}"
            );
        }
        assert!(ground_rows(&draw(&scene, 400, Some(View::Top))).is_empty());
        assert!(ground_rows(&draw(&scene, 400, Some(View::Angled))).is_empty());
    }
}

const GRID: [u8; 4] = [202, 206, 214, 255];
const AXIS: [u8; 4] = [140, 148, 162, 255];

/// Two small squares at opposite corners of a square of the side `size`, one red and one blue.
fn corners(size: f32) -> Scene {
    let small = size / 50.0;
    let mut triangles = wall([0.0, small], [0.0, small], 0.0, 0).to_vec();
    triangles.extend(wall([size - small, size], [size - small, size], 0.0, 1));
    Scene::new(triangles, colours(&[RED, BLUE]))
}

#[test]
fn the_grid_step_follows_the_size() {
    for (size, step) in [(100.0_f32, 10.0_f64), (4.0, 0.5), (0.05, 0.01)] {
        let picture = draw(&corners(size), 512, Some(View::Front));
        let red = bbox(&picture, 0).expect("red");
        let blue = bbox(&picture, 2).expect("blue");
        let metre = f64::from(blue[2] - red[0] + 1) / f64::from(size);
        // A row between two grid lines.
        let row = picture.height() / 2 + 7;
        let lines: Vec<u32> = (0..picture.width())
            .filter(|&x| {
                let p = picture.get_pixel(x, row).0;
                p == GRID || p == AXIS
            })
            .collect();
        assert!((5..=15).contains(&lines.len()), "{size}: {lines:?}");
        for pair in lines.windows(2) {
            let gap = f64::from(pair[1] - pair[0]);
            assert!((gap - step * metre).abs() <= 1.5, "{size}: {gap}");
        }
    }
}

#[test]
fn a_flat_model_is_drawn() {
    // A decal that is 0 m high.
    let decal = quad(
        [
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
        ],
        [0.0, 1.0, 0.0],
        1.0,
        0,
    );
    let mut scene = Scene::new(decal.to_vec(), colours(&[RED]));
    scene.ground = Some(0.0);
    for view in [None, Some(View::Front), Some(View::Side)] {
        draw(&scene, 128, view);
    }
    assert!(bbox(&draw(&scene, 128, Some(View::Top)), 0).is_some());
    assert!(bbox(&draw(&scene, 128, Some(View::Angled)), 0).is_some());

    // A model of one point, an empty scene and very small and very large models.
    let point = Triangle::new([[1.0; 3]; 3], [[0.0; 3]; 3], [[0.0; 2]; 3], 0);
    for triangles in [vec![point], Vec::new()] {
        draw(&Scene::new(triangles, colours(&[RED])), 64, None);
    }
    for size in [1e-30, 1e-7, 1e30, f32::MAX] {
        let mut scene = Scene::new(
            wall([0.0, size], [0.0, size], 0.0, 0).to_vec(),
            colours(&[RED]),
        );
        scene.ground = Some(0.0);
        draw(&scene, 128, None);
    }
    for far in [1e9, -1e30] {
        let scene = Scene::new(
            wall([far, far + 1.0], [0.0, 1.0], 0.0, 0).to_vec(),
            colours(&[RED]),
        );
        draw(&scene, 128, None);
    }
}

#[test]
fn every_size_gives_an_opaque_picture() {
    let mut scene = compass();
    scene.ground = Some(0.0);
    for (width, height) in [(64, 64), (65, 4096), (4096, 65), (333, 129)] {
        for view in [None, Some(View::Angled), Some(View::Front)] {
            let options = RenderOptions::new(width, height, view);
            let picture = render(&scene, &options).expect("draws");
            assert_eq!((picture.width(), picture.height()), (width, height));
            assert!(picture.pixels().all(|p| p.0[3] == 255));
        }
    }
}

#[test]
fn limits_are_errors() {
    let scene = compass();
    for side in [0, 63, 4097, u32::MAX] {
        for options in [
            RenderOptions::new(side, 128, None),
            RenderOptions::new(128, side, None),
        ] {
            let error = render(&scene, &options).expect_err("the side is out of range");
            assert!(error.to_string().contains("64"), "{error}");
        }
    }
    let one = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0)[0];
    let many = Scene::new(vec![one; MAX_TRIANGLES + 1], colours(&[RED]));
    let error = render(&many, &RenderOptions::default()).expect_err("too many triangles");
    assert!(error.to_string().contains("triangles"), "{error}");

    let missing = Scene::new(vec![one], Vec::new());
    let error = render(&missing, &RenderOptions::default()).expect_err("no such surface");
    assert!(error.to_string().contains("surface"), "{error}");

    let empty = Scene::new(vec![one], vec![Surface::Texture(RgbaImage::new(0, 4))]);
    let error = render(&empty, &RenderOptions::default()).expect_err("an empty texture");
    assert!(error.to_string().contains("texture"), "{error}");
}

#[test]
fn a_scene_that_costs_too_much_is_an_error() {
    // 100,000 triangles that each cover the whole picture.
    let one = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0)[0];
    let scene = Scene::new(vec![one; 100_000], colours(&[RED]));
    let error = render(&scene, &RenderOptions::new(1024, 1024, None)).expect_err("too much work");
    assert!(error.to_string().contains("cover"), "{error}");
}

#[test]
fn values_that_are_not_finite_are_skipped() {
    let good = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0);
    let clean = draw(&Scene::new(good.to_vec(), colours(&[RED])), 128, None);
    let mut triangles = good.to_vec();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut position = wall([0.0, 9.0], [0.0, 9.0], -1.0, 0)[0];
        position.positions[1][0] = bad;
        let mut uv = wall([0.0, 9.0], [0.0, 9.0], -1.0, 0)[0];
        uv.uvs[2][1] = bad;
        triangles.extend([position, uv]);
    }
    let mut scene = Scene::new(triangles, colours(&[RED]));
    scene.ground = Some(f32::NAN);
    assert!(draw(&scene, 128, None) == clean);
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

fn coloured_box() -> Scene {
    let mut triangles = cuboid([-1.0, 0.0, -2.0], [1.0, 1.0, 2.0], 0);
    triangles.extend(cuboid([0.0, 1.0, 0.5], [1.0, 1.5, 2.0], 1));
    triangles.extend(cuboid([1.0, 0.0, -2.0], [1.4, 0.4, -1.5], 2));
    let mut scene = Scene::new(triangles, colours(&[RED, GREEN, BLUE]));
    scene.ground = Some(0.0);
    scene
}

/// Two posts and a plank wall with a cut-out lattice above it.
fn textured_gate() -> Scene {
    let planks = RgbaImage::from_fn(16, 16, |x, y| {
        if x % 4 == 0 || y == 8 {
            Rgba([80, 50, 30, 255])
        } else {
            Rgba([170, 120, 70, 255])
        }
    });
    let lattice = RgbaImage::from_fn(16, 16, |x, y| {
        let alpha = if (x + y) % 8 < 3 || (x + 16 - y) % 8 < 3 {
            255
        } else {
            0
        };
        Rgba([60, 110, 60, alpha])
    });
    let mut triangles = cuboid([-1.7, 0.0, -0.15], [-1.4, 2.4, 0.15], 0);
    triangles.extend(cuboid([1.4, 0.0, -0.15], [1.7, 2.4, 0.15], 0));
    triangles.extend(quad(
        [
            [-1.4, 1.3, 0.0],
            [1.4, 1.3, 0.0],
            [1.4, 0.1, 0.0],
            [-1.4, 0.1, 0.0],
        ],
        [0.0, 0.0, -1.0],
        2.0,
        1,
    ));
    triangles.extend(quad(
        [
            [-1.4, 2.2, 0.0],
            [1.4, 2.2, 0.0],
            [1.4, 1.3, 0.0],
            [-1.4, 1.3, 0.0],
        ],
        [0.0, 0.0, -1.0],
        3.0,
        2,
    ));
    let mut scene = Scene::new(
        triangles,
        vec![
            Surface::Colour([120, 120, 125, 255]),
            Surface::Texture(planks),
            Surface::Texture(lattice),
        ],
    );
    scene.ground = Some(0.0);
    scene
}

#[test]
fn golden_sheet_of_a_coloured_box() {
    golden("box-sheet.png", &draw(&coloured_box(), 512, None));
}

#[test]
fn golden_view_of_a_textured_gate() {
    golden(
        "gate-angled.png",
        &draw(&textured_gate(), 384, Some(View::Angled)),
    );
}
