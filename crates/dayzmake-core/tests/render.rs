//! Tests of the model renderer.
#![cfg(feature = "render")]
#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::manual_assert_eq,
    clippy::assert_is_empty,
    reason = "helpers fail the test; assert_eq! would print whole pictures"
)]

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use dayzmake_core::image::{self, Rgba, RgbaImage};
use dayzmake_core::render::{
    LayerImage, Layered, MAX_TRIANGLES, RenderOptions, Scene, Surface, TextureMap, Theme, Triangle,
    Turn, UvSet, View, render,
};
use dayzmake_core::rvmat::UvTransform;
use sha1::{Digest, Sha1};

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

/// Every pixel well inside the red area has the full colour: no sample falls between two
/// triangles.
fn assert_solid(picture: &RgbaImage, what: &str) {
    let b = bbox(picture, 0).expect("the shape is drawn");
    let (x, y) = centre(b);
    let full = *picture.get_pixel(x, y);
    for y in b[1] + 2..b[3] - 1 {
        for x in b[0] + 2..b[2] - 1 {
            assert_eq!(*picture.get_pixel(x, y), full, "{what}: hole at {x},{y}");
        }
    }
}

#[test]
fn shared_edges_leave_no_holes() {
    // Two triangles with one diagonal, for several slopes.
    for height in [0.21, 0.55, 0.7, 1.0, 1.3, 2.9] {
        let scene = Scene::new(
            wall([0.0, 1.3], [0.0, height], 0.0, 0).to_vec(),
            colours(&[RED]),
        );
        let picture = draw(&scene, 333, Some(View::Front));
        assert_solid(&picture, "quad");
    }
    // A fan: many edges of many slopes that end in one point.
    let mut rim = Vec::new();
    for i in 0..13_u8 {
        let t = f32::from(i) / 13.0;
        rim.push([t, 0.0, 0.0]);
    }
    for i in 0..11_u8 {
        rim.push([1.0, f32::from(i) / 11.0, 0.0]);
    }
    for i in 0..17_u8 {
        rim.push([1.0 - f32::from(i) / 17.0, 1.0, 0.0]);
    }
    for i in 0..7_u8 {
        rim.push([0.0, 1.0 - f32::from(i) / 7.0, 0.0]);
    }
    let fan = rim
        .iter()
        .zip(rim.iter().cycle().skip(1))
        .map(|(&from, &to)| {
            Triangle::new(
                [[0.37, 0.58, 0.0], from, to],
                [[0.0, 0.0, -1.0]; 3],
                [[0.0; 2]; 3],
                0,
            )
        })
        .collect();
    let scene = Scene::new(fan, colours(&[RED]));
    for side in [128, 333, 500] {
        assert_solid(&draw(&scene, side, Some(View::Front)), "fan");
    }
}

/// The light of a normal in view axes (right, up, towards the viewer).
fn light(normal: [f64; 3]) -> f64 {
    let unit = |v: [f64; 3]| {
        let length = v.iter().map(|c| c * c).sum::<f64>().sqrt();
        v.map(|c| c / length)
    };
    let (n, l) = (unit(normal), unit([0.25, 0.5, 0.83]));
    let cosine: f64 = n.iter().zip(l).map(|(a, b)| a * b).sum();
    0.45 + 0.55 * cosine.max(0.0)
}

/// The tone curve on a channel value of 0 to 255.
fn toned(value: f64) -> f64 {
    let v = value / 255.0;
    f64::midpoint(v, v.sqrt()) * 255.0
}

#[test]
fn the_tone_curve_lifts_the_dark_colours_of_the_model_alone() {
    let wall_of = |colour| {
        let scene = Scene::new(
            wall([0.0, 1.0], [0.0, 1.0], 0.0, 0).to_vec(),
            colours(&[colour]),
        );
        draw(&scene, 256, Some(View::Front))
    };
    let lit = light([0.0, 0.0, 1.0]);
    let empty = draw(&Scene::new(Vec::new(), Vec::new()), 256, Some(View::Front));
    for value in [0, 16, 64, 160, 255] {
        let picture = wall_of([value, value, value, 255]);
        let middle = *picture.get_pixel(128, 128);
        let expected = toned(f64::from(value) * lit);
        assert!(
            (f64::from(middle.0[0]) - expected).abs() <= 0.5,
            "{value}: {middle:?}, expected {expected}"
        );
        // the page has its own colours
        assert_eq!(picture.get_pixel(2, 2), empty.get_pixel(2, 2));
    }
}

#[test]
fn smooth_normals_follow_the_formula() {
    let normals: [[f32; 3]; 3] = [[0.0, 0.0, -1.0], [0.9, 0.1, -0.42], [-0.2, 0.95, -0.24]];
    let triangle = Triangle::new(
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals,
        [[0.0; 2]; 3],
        0,
    );
    let scene = Scene::new(vec![triangle], colours(&[RED]));
    let picture = draw(&scene, 512, Some(View::Front));
    let b = bbox(&picture, 0).expect("drawn");
    // The normals in view axes of the front view: z points away from the viewer.
    let view = normals.map(|n| {
        let length = f64::from(n[0].mul_add(n[0], n[1].mul_add(n[1], n[2] * n[2]))).sqrt();
        [
            f64::from(n[0]) / length,
            f64::from(n[1]) / length,
            -f64::from(n[2]) / length,
        ]
    });
    for weights in [
        [0.5, 0.25, 0.25],
        [0.1, 0.8, 0.1],
        [0.1, 0.1, 0.8],
        [0.34, 0.33, 0.33],
    ] {
        let x = f64::from(b[0]) + f64::from(b[2] + 1 - b[0]) * weights[1];
        let y = f64::from(b[3] + 1) - f64::from(b[3] + 1 - b[1]) * weights[2];
        let at = |v: f64| format!("{v:.0}").parse::<u32>().expect("a pixel");
        let pixel = picture.get_pixel(at(x - 0.5), at(y - 0.5));
        let normal = [0, 1, 2].map(|axis| {
            (0..3)
                .map(|corner| weights[corner] * view[corner][axis])
                .sum()
        });
        let expected = toned(f64::from(RED[0]) * light(normal));
        assert!(
            (f64::from(pixel.0[0]) - expected).abs() <= 2.5,
            "{weights:?}: {pixel:?}, expected {expected}"
        );
    }
}

/// A coarse sphere of radius 1 with radial normals, tilted so that no edge is on an outline.
fn sphere() -> Scene {
    // Sines and cosines of the multiples of 30 degrees.
    let half = 0.866_025_4_f32;
    let circle: [[f32; 2]; 12] = [
        [1.0, 0.0],
        [half, 0.5],
        [0.5, half],
        [0.0, 1.0],
        [-0.5, half],
        [-half, 0.5],
        [-1.0, 0.0],
        [-half, -0.5],
        [-0.5, -half],
        [0.0, -1.0],
        [0.5, -half],
        [half, -0.5],
    ];
    // From the south pole to the north pole: radius and height.
    let rings: [[f32; 2]; 7] = [
        [0.0, -1.0],
        [0.5, -half],
        [half, -0.5],
        [1.0, 0.0],
        [half, 0.5],
        [0.5, half],
        [0.0, 1.0],
    ];
    // Two turns with the cosine 0.96 and the sine 0.28.
    let turn = |a: f32, b: f32| [0.96 * a - 0.28 * b, 0.28 * a + 0.96 * b];
    let point = |[r, y]: [f32; 2], [c, s]: [f32; 2]| {
        let [y, z] = turn(y, r * s);
        let [x, z] = turn(r * c, z);
        [x, y, z]
    };
    let mut triangles = Vec::new();
    for pair in rings.windows(2) {
        for (&from, &to) in circle.iter().zip(circle.iter().cycle().skip(1)) {
            let [a, b, c, d] = [
                point(pair[0], from),
                point(pair[0], to),
                point(pair[1], to),
                point(pair[1], from),
            ];
            triangles.push(Triangle::new([a, b, c], [a, b, c], [[0.0; 2]; 3], 0));
            triangles.push(Triangle::new([a, c, d], [a, c, d], [[0.0; 2]; 3], 0));
        }
    }
    Scene::new(triangles, colours(&[RED]))
}

#[test]
fn the_rim_of_a_sphere_has_no_reversed_light() {
    for view in [View::Front, View::Side, View::Top] {
        let picture = draw(&sphere(), 512, Some(view));
        let b = bbox(&picture, 0).expect("drawn");
        let (cx, cy) = centre(b);
        let radius = f64::from(b[2] - b[0]) / 2.0;
        let mut checked = 0;
        for (x, y, pixel) in picture.enumerate_pixels() {
            let (dx, dy) = (f64::from(x) - f64::from(cx), f64::from(y) - f64::from(cy));
            // The rim at the lower left, away from the light. A pixel with little green has
            // no page colour mixed in.
            let rim = (dx * dx + dy * dy).sqrt() > 0.93 * radius
                && dx < -0.5 * radius
                && dy > 0.5 * radius;
            if rim && pixel.0[0] > 60 && pixel.0[1] < 40 {
                checked += 1;
                // Only the ambient light: 230 x 0.45, with the tone curve.
                assert!(pixel.0[0] <= 137, "{view:?} at {x},{y}: {pixel:?}");
            }
        }
        assert!(checked > 100, "{checked}");
    }
}

fn four_texels() -> Surface {
    let mut texture = RgbaImage::new(2, 2);
    texture.put_pixel(0, 0, Rgba(RED));
    texture.put_pixel(1, 0, Rgba(GREEN));
    texture.put_pixel(0, 1, Rgba(BLUE));
    texture.put_pixel(1, 1, Rgba(WHITE));
    Surface::Texture(Arc::new(texture))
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
        vec![Surface::Texture(Arc::new(texture)), Surface::Colour(BLUE)],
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

    let empty = Scene::new(
        vec![one],
        vec![Surface::Texture(Arc::new(RgbaImage::new(0, 4)))],
    );
    let error = render(&empty, &RenderOptions::default()).expect_err("an empty texture");
    assert!(error.to_string().contains("texture"), "{error}");
}

#[test]
fn a_scene_that_costs_too_much_is_an_error() {
    // 100,000 triangles that each cover the whole picture.
    let one = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0)[0];
    let scene = Scene::new(vec![one; 100_000], colours(&[RED]));
    let error = render(&scene, &RenderOptions::new(1024, 1024, None)).expect_err("too much work");
    let text = error.to_string();
    for part in ["cover", "2147483648", "smaller picture"] {
        assert!(text.contains(part), "{error}");
    }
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

const TEXT: [u8; 4] = [40, 44, 52, 255];

#[test]
fn labels_stay_in_their_cell() {
    let mut boxed = Scene::new(
        cuboid([-1.0, 0.0, -2.0], [1.4, 1.5, 2.0], 0),
        colours(&[RED]),
    );
    boxed.ground = Some(0.0);
    let high = Scene::new(
        cuboid([0.0, 1000.0, 0.0], [0.05, 1000.05, 0.05], 0),
        colours(&[RED]),
    );
    let large = Scene::new(
        cuboid([-12345.0, 0.0, 0.0], [-12245.0, 3.0, 100.0], 0),
        colours(&[RED]),
    );
    let views = [
        None,
        Some(View::Front),
        Some(View::Side),
        Some(View::Top),
        Some(View::Angled),
    ];
    let sizes = [
        (64, 64),
        (100, 100),
        (128, 128),
        (200, 200),
        (256, 256),
        (300, 300),
        (512, 512),
        (1024, 1024),
        (4096, 200),
        (200, 4096),
        (777, 431),
    ];
    for scene in [&boxed, &high, &large] {
        for ((width, height), degrees) in sizes
            .into_iter()
            .flat_map(|size| [(size, 0.0), (size, 180.0)])
        {
            for view in views {
                let turn = Turn::from_degrees(degrees).expect("finite");
                let options = RenderOptions::new(width, height, view).with_turn(turn);
                let picture = render(scene, &options).expect("draws");
                let (columns, rows) = if view.is_none() {
                    (vec![0, width / 2, width], vec![0, height / 2, height])
                } else {
                    (vec![0, width], vec![0, height])
                };
                for (x, y, pixel) in picture.enumerate_pixels() {
                    // Two pixels on each side of a border of a cell (one is the separator).
                    let near = |at: u32, borders: &[u32]| {
                        borders.iter().any(|&b| at + 1 >= b && at < b + 2)
                    };
                    assert!(
                        pixel.0 != TEXT || !(near(x, &columns) || near(y, &rows)),
                        "{options:?}: a label at the edge of its cell at {x},{y}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_grid_reaches_the_edges() {
    for (width, height, view) in [
        (4096, 200, View::Front),
        (4096, 200, View::Top),
        (200, 4096, View::Front),
        (200, 4096, View::Side),
    ] {
        let options = RenderOptions::new(width, height, Some(view));
        let picture = render(&corners(1.0), &options).expect("draws");
        let is_grid = |x: u32, y: u32| {
            let p = picture.get_pixel(x, y).0;
            p == GRID || p == AXIS
        };
        // The lines across the longer side, seen along a probe line.
        let wide = width > height;
        let length = width.max(height);
        let found: Vec<u32> = (0..length)
            .filter(|&at| {
                if wide {
                    is_grid(at, height / 2 + 7)
                } else {
                    is_grid(width / 2 + 7, at)
                }
            })
            .collect();
        let gap = found
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .max()
            .expect("some lines");
        let (first, last) = (found[0], found[found.len() - 1]);
        // The margin of the labels is less than 100 pixels.
        assert!(
            first <= gap + 100 && last + gap + 100 >= length,
            "{options:?}: {first} {last} {gap}"
        );
    }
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
            Surface::Texture(Arc::new(planks)),
            Surface::Texture(Arc::new(lattice)),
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

/// The default options give the same bytes as before the options of plain pictures: these values come from the
/// code without them.
#[test]
fn the_default_pictures_keep_their_bytes() {
    let found = [None, Some(View::Front), Some(View::Angled)].map(|view| {
        let picture = draw(&textured_gate(), 512, view);
        let mut hex = String::new();
        for byte in Sha1::digest(picture.as_raw()) {
            write!(hex, "{byte:02x}").expect("a string");
        }
        hex
    });
    assert_eq!(
        found,
        [
            "f66e9058f72110ea53ae7ce71562ca8bcfafa834",
            "01bde6f95f55669efb92d3725fddaa036f192b69",
            "c62133983196bab76e6742a211e0918a57aec84e",
        ]
    );
}

const PAGE: [u8; 4] = [236, 238, 242, 255];
const BACKDROP: [u8; 4] = [10, 90, 60, 77];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

fn drawn(scene: &Scene, options: RenderOptions) -> RgbaImage {
    render(scene, &options).expect("the scene draws")
}

fn square(view: Option<View>) -> RenderOptions {
    RenderOptions::new(128, 128, view)
}

#[test]
fn plain_pictures_are_not_the_default() {
    let options = RenderOptions::new(128, 128, None);
    assert!(options.decorations && RenderOptions::default().decorations);
    assert_eq!(options.background, PAGE);
    assert_eq!(RenderOptions::default().background, PAGE);
    let plain = options.without_decorations().with_background(BACKDROP);
    assert!(!plain.decorations);
    assert_eq!(plain.background, BACKDROP);
}

#[test]
fn the_background_is_exact_where_nothing_is_drawn() {
    let mut scene = Scene::new(
        wall([0.0, 1.0], [0.0, 1.0], 0.0, 0).to_vec(),
        colours(&[RED]),
    );
    scene.ground = Some(0.0);
    for view in [None, Some(View::Front)] {
        let options = RenderOptions::new(512, 512, view);
        let usual = drawn(&scene, options);
        let other = drawn(&scene, options.with_background(BACKDROP));
        let mut untouched = 0;
        for (a, b) in usual.pixels().zip(other.pixels()) {
            assert_eq!(a.0 == PAGE, b.0 == BACKDROP, "{view:?}: {a:?} {b:?}");
            untouched += u32::from(a.0 == PAGE);
            // the grid, the ground line and the labels stay opaque
            if [GRID, AXIS, TEXT].contains(&a.0) {
                assert_eq!(a, b);
            }
        }
        assert!(untouched > 1000);

        let plain = drawn(
            &scene,
            options.without_decorations().with_background(BACKDROP),
        );
        let [x0, y0, x1, y1] = bbox(&plain, 0).expect("drawn");
        for (x, y, pixel) in plain.enumerate_pixels() {
            // the sheet has the wall in several cells
            if view.is_some() && !(x0..=x1).contains(&x) && !(y0..=y1).contains(&y) {
                assert_eq!(pixel.0, BACKDROP, "{view:?} at {x},{y}");
            }
        }
        assert_eq!(plain.get_pixel(0, 0).0, BACKDROP);
    }
}

#[test]
fn the_dark_theme_changes_only_the_page_and_the_decorations() {
    let light = RenderOptions::new(512, 512, None);
    assert_eq!(light.theme, Theme::Light);
    assert_eq!(light.with_theme(Theme::Dark).background, [0, 0, 0, 255]);
    assert_eq!(
        light.with_theme(Theme::Dark).with_theme(Theme::Light),
        light
    );
    let own = light.with_theme(Theme::Dark).with_background(BACKDROP);
    assert_eq!((own.theme, own.background), (Theme::Dark, BACKDROP));

    let mut scene = coloured_box();
    scene.ground = Some(0.0);
    let pairs = [
        (PAGE, [0, 0, 0, 255]),
        (GRID, [58, 62, 70, 255]),
        (AXIS, [150, 156, 168, 255]),
        (TEXT, [255, 255, 255, 255]),
        (GROUND, [224, 128, 48, 255]),
    ];
    for view in [
        None,
        Some(View::Front),
        Some(View::Side),
        Some(View::Top),
        Some(View::Angled),
    ] {
        let options = RenderOptions::new(512, 512, view);
        let usual = drawn(&scene, options);
        let dark = drawn(&scene, options.with_theme(Theme::Dark));
        let mut seen = [0; 5];
        for (a, b) in usual.pixels().zip(dark.pixels()) {
            match pairs.iter().position(|(light, _)| *light == a.0) {
                Some(at) => {
                    assert_eq!(b.0, pairs[at].1, "{view:?}: {a:?}");
                    seen[at] += 1;
                }
                // the model, or its edge over the page
                None => assert!(pairs.iter().all(|(light, _)| *light != b.0), "{b:?}"),
            }
        }
        assert!(seen[0] > 1000 && seen[3] > 10, "{view:?}: {seen:?}");
        // without decorations and on one background, nothing is left that a theme may change
        let plain = |theme| {
            let options = options.without_decorations().with_theme(theme);
            drawn(&scene, options.with_background(BACKDROP))
        };
        assert!(plain(Theme::Light) == plain(Theme::Dark), "{view:?}");
        if view.is_none() {
            assert!(seen.iter().all(|&count| count > 10), "{seen:?}");
        }
    }
}

#[test]
fn a_transparent_background_gives_soft_edges_without_a_rim() {
    let triangle = Triangle::new(
        [[0.0, 0.0, 0.0], [1.3, 0.2, 0.0], [0.4, 1.0, 0.0]],
        [[0.0, 0.0, -1.0]; 3],
        [[0.0; 2]; 3],
        0,
    );
    let scene = Scene::new(vec![triangle], colours(&[RED]));
    // a background with a colour of its own: it must not show in the edge pixels
    let options = square(Some(View::Front))
        .without_decorations()
        .with_background([0, 255, 0, 0]);
    let picture = drawn(&scene, options);
    let full = *picture.get_pixel(64, 70);
    assert_eq!(full.0[3], 255);
    let mut between = 0;
    for pixel in picture.pixels() {
        match pixel.0[3] {
            0 => assert_eq!(pixel.0, [0, 255, 0, 0]),
            alpha => {
                between += u32::from(alpha < 255);
                assert_eq!(pixel.0[..3], full.0[..3], "{pixel:?}");
            }
        }
    }
    assert!(between > 20);
}

#[test]
fn the_edge_alpha_and_colour_are_weighted_by_alpha() {
    let scene = Scene::new(
        wall([0.0, 1.0], [0.0, 1.0], 0.0, 0).to_vec(),
        colours(&[WHITE]),
    );
    // The wall fills 92 %: the edges are at 4.48 and 107.52 of 112 pixels, between two samples.
    let options = RenderOptions::new(112, 112, Some(View::Front)).without_decorations();
    let white = drawn(&scene, options.with_background(CLEAR))
        .get_pixel(50, 50)
        .0;
    let backdrop = [0, 0, 0, 128];
    let picture = drawn(&scene, options.with_background(backdrop));
    let mut edges = 0;
    for pixel in picture.pixels().filter(|p| p.0 != backdrop && p.0 != white) {
        let samples = |n: u32| {
            let sum = n * 255 + (4 - n) * 128;
            let colour = (n * 255 * u32::from(white[0]) + sum / 2) / sum;
            [colour, (sum + 2) / 4]
        };
        let found = [u32::from(pixel.0[0]), u32::from(pixel.0[3])];
        assert!((1..4).any(|n| samples(n) == found), "{pixel:?}");
        edges += 1;
    }
    assert!(edges > 0);
}

#[test]
fn an_undecorated_angled_picture_fills_the_plot() {
    let scene = Scene::new(
        cuboid([-1.0, 0.0, -2.0], [1.0, 1.0, 2.0], 0),
        colours(&[RED]),
    );
    let size = |options| {
        let [x0, y0, x1, y1] = bbox(&drawn(&scene, options), 0).expect("drawn");
        (x1 - x0 + 1).max(y1 - y0 + 1)
    };
    let decorated = size(square(Some(View::Angled)));
    let plain = size(square(Some(View::Angled)).without_decorations());
    // FILL * 128 is 117.76 pixels.
    assert!((117..=119).contains(&plain), "{plain}");
    assert!(plain > decorated, "{plain} {decorated}");
}

#[test]
fn an_undecorated_picture_does_not_frame_the_ground() {
    let mut scene = coloured_box();
    let options = square(Some(View::Front)).without_decorations();
    scene.ground = None;
    let without = drawn(&scene, options);
    scene.ground = Some(-50.0);
    assert!(drawn(&scene, options) == without);
}

#[test]
fn an_undecorated_sheet_has_no_separators() {
    let empty = Scene::new(Vec::new(), Vec::new());
    for scene in [empty, coloured_box()] {
        let options = square(None).without_decorations().with_background(BACKDROP);
        let picture = drawn(&scene, options);
        for at in 0..128 {
            assert_eq!(picture.get_pixel(64, at).0, BACKDROP, "column, {at}");
            assert_eq!(picture.get_pixel(at, 64).0, BACKDROP, "row, {at}");
        }
    }
}

const LAYERS: [[u8; 4]; 4] = [RED, GREEN, BLUE, [220, 200, 20, 255]];

fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> LayerImage {
    LayerImage::Texture(Arc::new(RgbaImage::from_fn(width, height, |x, y| {
        Rgba(pixels[(y * width + x) as usize])
    })))
}

/// An image of `columns` x `rows` blocks of 8 x 8 texels, one colour each.
fn blocks(columns: u32, rows: u32, colours: &[[u8; 4]]) -> LayerImage {
    LayerImage::Texture(Arc::new(RgbaImage::from_fn(
        columns * 8,
        rows * 8,
        |x, y| Rgba(colours[(y / 8 * columns + x / 8) as usize]),
    )))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a layer of a surface is an Option"
)]
fn plain(image: LayerImage) -> Option<TextureMap> {
    Some(TextureMap::new(image, UvSet::First, UvTransform::IDENTITY))
}

fn solid_layers() -> [Option<TextureMap>; 4] {
    LAYERS.map(|colour| plain(LayerImage::Colour(colour)))
}

/// A mask of 2 x 2 texels: black, red, green, blue.
fn four_mask() -> Option<TextureMap> {
    plain(blocks(
        2,
        2,
        &[
            [0, 0, 0, 255],
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
        ],
    ))
}

/// The front view of a wall of 1 m with the surface.
fn wall_of(surface: Surface, second: Option<[[f32; 2]; 2]>) -> RgbaImage {
    let mut triangles = wall([0.0, 1.0], [0.0, 1.0], 0.0, 0).to_vec();
    if let Some([scale, offset]) = second {
        for triangle in &mut triangles {
            let uvs = triangle
                .uvs
                .map(|uv| [uv[0] * scale[0] + offset[0], uv[1] * scale[1] + offset[1]]);
            *triangle = triangle.with_second_uvs(uvs);
        }
    }
    draw(
        &Scene::new(triangles, vec![surface]),
        256,
        Some(View::Front),
    )
}

fn layered(layers: [Option<TextureMap>; 4], mask: Option<TextureMap>) -> Surface {
    Surface::Layered(Box::new(Layered::new(layers, mask)))
}

/// The pixel of the wall at `(u, v)`.
fn at_uv(picture: &RgbaImage, u: f64, v: f64) -> [u8; 4] {
    let white = wall_of(Surface::Colour(WHITE), None);
    let empty = draw(
        &Scene::new(
            wall([0.0, 1.0], [0.0, 1.0], 0.0, 0).to_vec(),
            vec![Surface::Colour([0; 4])],
        ),
        256,
        Some(View::Front),
    );
    let inside: Vec<(u32, u32)> = white
        .enumerate_pixels()
        .filter(|(x, y, pixel)| empty.get_pixel(*x, *y) != *pixel)
        .map(|(x, y, _)| (x, y))
        .collect();
    let min_x = inside.iter().map(|p| p.0).min().expect("a wall");
    let max_x = inside.iter().map(|p| p.0).max().expect("a wall");
    let min_y = inside.iter().map(|p| p.1).min().expect("a wall");
    let max_y = inside.iter().map(|p| p.1).max().expect("a wall");
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place in the picture, between low and high"
    )]
    let place = |low: u32, high: u32, at: f64| low + (f64::from(high - low) * at).round() as u32;
    picture
        .get_pixel(place(min_x, max_x, u), place(min_y, max_y, v))
        .0
}

/// The colour of a wall of this colour, as drawn.
fn shade(colour: [u8; 4]) -> [u8; 4] {
    at_uv(&wall_of(Surface::Colour(colour), None), 0.5, 0.5)
}

fn close(got: [u8; 4], want: [u8; 4]) -> bool {
    got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 3)
}

#[test]
fn the_four_mask_colours_pick_the_four_layers() {
    let picture = wall_of(layered(solid_layers(), four_mask()), None);
    for (index, (u, v)) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
        .into_iter()
        .enumerate()
    {
        let got = at_uv(&picture, u, v);
        assert!(close(got, shade(LAYERS[index])), "{index}: {got:?}");
    }
}

#[test]
fn a_mask_between_two_channels_blends_the_layers() {
    let mask = plain(image(1, 1, &[[128, 0, 0, 255]]));
    let picture = wall_of(layered(solid_layers(), mask), None);
    let mixed = [125, 110, 20, 255]; // red towards green by 128/255
    let got = at_uv(&picture, 0.5, 0.5);
    assert!(close(got, shade(mixed)), "{got:?} {:?}", shade(mixed));
}

#[test]
fn a_layer_has_its_scale_and_offset() {
    let texture = blocks(2, 1, &[RED, GREEN]);
    let moved = |scale: f32, offset: f32| {
        let transform = UvTransform::new(
            [scale, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [offset, 0.0, 0.0],
        );
        let layers = [
            Some(TextureMap::new(texture.clone(), UvSet::First, transform)),
            None,
            None,
            None,
        ];
        at_uv(&wall_of(layered(layers, None), None), 0.25, 0.5)
    };
    assert!(close(moved(1.0, 0.0), shade(RED)));
    assert!(close(moved(3.0, 0.0), shade(GREEN)), "scale");
    assert!(close(moved(1.0, 0.5), shade(GREEN)), "offset");
}

#[test]
fn the_mask_can_use_the_second_uv_set() {
    let mask = Some(TextureMap::new(
        blocks(2, 1, &[[0, 0, 0, 255], [255, 0, 0, 255]]),
        UvSet::Second,
        UvTransform::IDENTITY,
    ));
    // set 1 runs backwards
    let second = Some([[-1.0, 1.0], [1.0, 0.0]]);
    let picture = wall_of(layered(solid_layers(), mask), second);
    assert!(close(at_uv(&picture, 0.25, 0.5), shade(GREEN)));
    assert!(close(at_uv(&picture, 0.75, 0.5), shade(RED)));
}

#[test]
fn without_a_mask_or_a_layer_the_rest_shows() {
    let centre = |layers, mask| at_uv(&wall_of(layered(layers, mask), None), 0.75, 0.25);
    // the pixel is red in the mask: the second layer
    assert!(close(centre(solid_layers(), four_mask()), shade(GREEN)));
    assert!(close(centre(solid_layers(), None), shade(RED)));
    let mut without_second = solid_layers();
    without_second[1] = None;
    assert!(close(centre(without_second, four_mask()), shade(RED)));
    let mut without_first = solid_layers();
    without_first[0] = None;
    assert!(close(centre(without_first, None), shade(GREEN)));
    let none = [None, None, None, None];
    assert!(close(
        centre(none, four_mask()),
        shade([128, 128, 128, 255])
    ));
}

#[test]
fn a_tiled_layer_has_no_grain() {
    let pixels: Vec<[u8; 4]> = (0..256 * 256)
        .map(|n| {
            if (n % 256 + n / 256) % 2 == 0 {
                [0, 0, 0, 255]
            } else {
                WHITE
            }
        })
        .collect();
    let transform = UvTransform::new(
        [7.3, 0.0, 0.0],
        [0.0, 7.3, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0],
    );
    let layers = [
        Some(TextureMap::new(
            image(256, 256, &pixels),
            UvSet::First,
            transform,
        )),
        None,
        None,
        None,
    ];
    let picture = wall_of(layered(layers, None), None);
    let mean = at_uv(&picture, 0.5, 0.5);
    assert!(close(mean, shade([128, 128, 128, 255])), "{mean:?}");
    for step in 1..20 {
        let got = at_uv(&picture, f64::from(step) / 20.0, f64::from(step) / 21.0);
        assert!(close(got, mean), "{got:?} {mean:?}");
    }
}

#[test]
fn an_empty_layer_texture_is_an_error() {
    let layers = [plain(image(0, 0, &[])), None, None, None];
    let scene = Scene::new(
        wall([0.0, 1.0], [0.0, 1.0], 0.0, 0).to_vec(),
        vec![layered(layers, None)],
    );
    assert!(render(&scene, &RenderOptions::new(128, 128, None)).is_err());
}

/// The front view of a wall with one layer of 2 x 2 colours under `transform`.
fn quarters(transform: UvTransform) -> RgbaImage {
    let texture = blocks(2, 2, &LAYERS);
    let layers = [
        Some(TextureMap::new(texture, UvSet::First, transform)),
        None,
        None,
        None,
    ];
    wall_of(layered(layers, None), None)
}

/// The colours at the centres of the four quarters of the wall: top left, top right, bottom left and right.
fn assert_quarters(picture: &RgbaImage, wanted: [usize; 4]) {
    let places = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];
    for ((u, v), index) in places.into_iter().zip(wanted) {
        let got = at_uv(picture, u, v);
        assert!(close(got, shade(LAYERS[index])), "{u} {v}: {got:?}");
    }
}

#[test]
fn a_layer_has_its_offset_in_v() {
    let identity = UvTransform::IDENTITY;
    let moved = UvTransform::new(identity.aside, identity.up, identity.dir, [0.0, 0.5, 0.0]);
    assert_quarters(&quarters(identity), [0, 1, 2, 3]);
    assert_quarters(&quarters(moved), [2, 3, 0, 1]);
}

#[test]
fn a_layer_can_be_turned_by_a_quarter() {
    // u' = -v and v' = u
    let turned = UvTransform::new(
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0],
    );
    assert_quarters(&quarters(turned), [1, 3, 0, 2]);
}

#[test]
fn two_full_channels_of_the_mask_blend_in_the_order_red_green_blue() {
    for (mask, wanted) in [
        ([255, 255, 0, 255], 2),
        ([255, 0, 255, 255], 3),
        ([0, 255, 255, 255], 3),
    ] {
        let mask = plain(image(1, 1, &[mask]));
        let picture = wall_of(layered(solid_layers(), mask), None);
        let got = at_uv(&picture, 0.5, 0.5);
        assert!(close(got, shade(LAYERS[wanted])), "{wanted}: {got:?}");
    }
}

/// The work of a layered surface counts the reads of its maps: a drawing whose samples are within the limit
/// is too much when each sample reads four layers and a mask.
#[test]
fn the_work_limit_counts_the_maps_of_a_layered_surface() {
    let layered = Layered::new(solid_layers(), four_mask());
    let triangles: Vec<Triangle> = (0..24)
        .flat_map(|_| wall([0.0, 1.0], [0.0, 1.0], 0.0, 0))
        .collect();
    let scene = Scene::new(triangles, vec![Surface::Layered(Box::new(layered))]);
    let options = RenderOptions::new(4096, 4096, Some(View::Front));
    let error = render(&scene, &options).expect_err("too much work");
    assert!(error.to_string().contains("reads of their maps"), "{error}");
}

fn turned(view: Option<View>, degrees: f64) -> RenderOptions {
    let turn = Turn::from_degrees(degrees).expect("a finite angle");
    RenderOptions::new(512, 512, view).with_turn(turn)
}

/// A box with one colour for each of the faces towards -z, +z, -x and +x, open at the top.
fn four_faces() -> Scene {
    let faces = cuboid([-1.0, 0.0, -2.0], [1.4, 1.5, 2.0], 0);
    let mut scene = Scene::new(faces[..8].to_vec(), colours(&[RED, GREEN, BLUE, WHITE]));
    for (at, triangle) in scene.triangles.iter_mut().enumerate() {
        triangle.surface = at / 2;
    }
    scene
}

#[test]
fn a_turn_is_modulo_360_and_finite() {
    let degrees = |value| Turn::from_degrees(value).expect("finite").degrees();
    for (value, wanted) in [
        (0.0, 0.0),
        (-0.0, 0.0),
        (360.0, 0.0),
        (-1e-300, 0.0),
        (-90.0, 270.0),
        (450.0, 90.0),
        (30.5, 30.5),
    ] {
        assert_eq!(
            f64::to_bits(degrees(value)),
            f64::to_bits(wanted),
            "{value}"
        );
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Turn::from_degrees(value).is_err());
    }
}

#[test]
fn front_shows_the_four_sides_clockwise() {
    // at 0 the face towards -z, at 90 the one towards -x, at 180 +z, at 270 +x
    for (degrees, face) in [
        (0.0, Some(0)),
        (90.0, Some(2)),
        (180.0, Some(1)),
        (270.0, None),
    ] {
        let picture = drawn(&four_faces(), turned(Some(View::Front), degrees));
        assert_eq!(hue(*picture.get_pixel(280, 250)), face, "{degrees}");
        // Side looks 90 degrees further.
        let side = drawn(&four_faces(), turned(Some(View::Side), degrees - 90.0));
        assert!(side == picture, "{degrees}");
    }
}

#[test]
fn a_turned_top_view_has_the_direction_of_front_up() {
    let places = |degrees| {
        let picture = drawn(&compass(), turned(Some(View::Top), degrees));
        [0, 1, 2].map(|c| centre(bbox(&picture, c).expect("each cube is visible")))
    };
    let [x, y, z] = places(90.0);
    assert!(x.1 + 40 < y.1 && z.0 + 40 < y.0, "{x:?} {y:?} {z:?}");
    let [x, y, z] = places(180.0);
    assert!(x.0 + 40 < y.0 && y.1 + 40 < z.1, "{x:?} {y:?} {z:?}");
}

#[test]
fn the_angled_view_takes_any_turn() {
    let places = |degrees| {
        let picture = drawn(&compass(), turned(Some(View::Angled), degrees));
        [0, 1, 2].map(|c| centre(bbox(&picture, c).expect("each cube is visible")))
    };
    // the opposite corner: +x goes left and near, +z goes right and near
    let [x, y, z] = places(180.0);
    assert!(x.0 + 30 < y.0 && y.0 + 30 < z.0, "{x:?} {y:?} {z:?}");
    // At 45 degrees it looks along +x: +z is left, +x is in the middle and higher.
    let [x, y, z] = places(45.0);
    assert!(x.0.abs_diff(y.0) < 3 && z.0 + 30 < x.0 && x.1 + 30 < z.1);
}

#[test]
fn only_the_angled_view_takes_a_turn_between_the_quarters() {
    for view in [None, Some(View::Front), Some(View::Side), Some(View::Top)] {
        let options = turned(view, 45.0);
        let error = render(&four_faces(), &options).expect_err("no axis along the page");
        assert!(error.to_string().contains("multiple of 90"), "{error}");
        assert!(options.check().is_err());
        assert!(turned(view, 270.0).check().is_ok());
    }
    assert!(turned(Some(View::Angled), 45.0).check().is_ok());
}

/// The bytes are the same on every machine, also for an angle that needs a sine.
#[test]
fn turned_pictures_keep_their_bytes() {
    let found = [(None, 180.0), (Some(View::Angled), 33.3)].map(|(view, degrees)| {
        let picture = drawn(&coloured_box(), turned(view, degrees));
        let mut hex = String::new();
        for byte in Sha1::digest(picture.as_raw()) {
            write!(hex, "{byte:02x}").expect("a string");
        }
        hex
    });
    assert_eq!(
        found,
        [
            "820a3356f482c84035a573bb828fda91cde9fe13",
            "6c0dfea9ed5fa4fdd79fac36bcef73fe2292144a",
        ]
    );
}
