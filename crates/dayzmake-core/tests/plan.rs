//! Floor plans as SVG, on synthetic models made of boxes.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "helpers of the tests"
)]

use dayzmake_core::building::{
    BuildingShape, Entrance, EntranceKind, InnerDoor, Mesh, Meshes, Rect, Selection, building_shape,
};
use dayzmake_core::plan::{Mark, MarkKind, Plan, PlanOptions, marks_of};

/// A box from the lower to the upper corner (x, y, z).
#[derive(Clone, Copy)]
struct Block([f32; 3], [f32; 3]);

const FACES: [[u32; 4]; 6] = [
    [0, 1, 3, 2],
    [4, 6, 7, 5],
    [0, 4, 5, 1],
    [2, 3, 7, 6],
    [0, 2, 6, 4],
    [1, 5, 7, 3],
];

/// The collision mesh of `walls` and the named `doors`: every box is a component, a door also has a selection.
fn collision(walls: &[Block], doors: &[(&str, Block)]) -> Mesh {
    let (mut positions, mut triangles, mut selections) = (Vec::new(), Vec::new(), Vec::new());
    let named = walls.iter().map(|b| (None, *b));
    let named = named.chain(doors.iter().map(|(n, b)| (Some(*n), *b)));
    for (i, (door, block)) in named.enumerate() {
        let first = u32::try_from(positions.len()).unwrap();
        for corner in 0..8_usize {
            positions.push(std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    block.0[axis]
                } else {
                    block.1[axis]
                }
            }));
        }
        let start = u32::try_from(triangles.len()).unwrap();
        for [a, b, c, d] in FACES.map(|f| f.map(|v| v + first)) {
            triangles.extend([[a, b, c], [a, c, d]]);
        }
        let own: Vec<u32> = (start..start + 12).collect();
        selections.push(Selection::new(
            format!("Component{:02}", i + 1),
            Vec::new(),
            own.clone(),
        ));
        if let Some(name) = door {
            selections.push(Selection::new(name, Vec::new(), own));
        }
    }
    Mesh::new(positions, triangles, selections)
}

/// Level floors: each is (x0, z0, x1, z1, height).
fn floors(list: &[[f32; 5]]) -> Mesh {
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    for [x0, z0, x1, z1, y] in list {
        let first = u32::try_from(positions.len()).unwrap();
        positions.extend([
            [*x0, *y, *z0],
            [*x1, *y, *z0],
            [*x1, *y, *z1],
            [*x0, *y, *z1],
        ]);
        triangles.extend([[first, first + 1, first + 2], [first, first + 2, first + 3]]);
    }
    Mesh::new(positions, triangles, Vec::new())
}

fn model(walls: &[Block], doors: &[(&str, Block)], road: &[[f32; 5]]) -> Meshes {
    Meshes::new(collision(walls, doors), Some(floors(road)), 0.0)
}

/// A wall 0.2 m thick from (x0, z0) to (x1, z1), 1 m into the ground and 3 m high.
fn wall(x0: f32, z0: f32, x1: f32, z1: f32) -> Block {
    Block(
        [x0.min(x1) - 0.1, -1.0, z0.min(z1) - 0.1],
        [x0.max(x1) + 0.1, 3.0, z0.max(z1) + 0.1],
    )
}

/// A house of 10 m x 6 m: a door in the south wall, two closed rooms with a door between them, a room that is
/// open to the north, a window in its east wall from 1.0 to 1.4 m, a porch and a floor upstairs.
fn house() -> Meshes {
    let walls = [
        wall(-5.0, -3.0, -5.0, 3.0),
        wall(5.0, -3.0, 5.0, -1.0),
        wall(5.0, 1.0, 5.0, 3.0),
        Block([4.9, -1.0, -0.9], [5.1, 1.0, 0.9]),
        Block([4.9, 1.4, -0.9], [5.1, 3.0, 0.9]),
        wall(-5.0, -3.0, -0.6, -3.0),
        wall(0.6, -3.0, 5.0, -3.0),
        wall(-5.0, 3.0, 2.9, 3.0),
        wall(4.1, 3.0, 5.0, 3.0),
        wall(2.0, -3.0, 2.0, 3.0),
        wall(-2.0, -3.0, -2.0, 0.4),
        wall(-2.0, 1.6, -2.0, 3.0),
        Block([-5.1, 2.8, -3.1], [5.1, 3.2, 3.1]),
    ];
    let doors = [
        ("doors1", Block([-0.5, 0.1, -3.05], [0.5, 2.1, -2.95])),
        ("doors2", Block([-2.05, 0.1, 0.5], [-1.95, 2.1, 1.5])),
    ];
    let road = [
        [-4.9, -2.9, 4.9, 2.9, 0.1],
        [-1.0, -4.0, 1.0, -3.1, 0.1],
        [-4.5, -2.0, -3.0, 2.0, 1.6],
        [-4.0, -2.0, 4.0, 2.0, 2.5],
    ];
    model(&walls, &doors, &road)
}

/// A carport: a roof on four posts, with a floor.
fn carport() -> Meshes {
    let post = |x: f32, z: f32| Block([x - 0.1, -0.5, z - 0.1], [x + 0.1, 2.4, z + 0.1]);
    let walls = [
        post(-2.5, -3.0),
        post(2.5, -3.0),
        post(-2.5, 3.0),
        post(2.5, 3.0),
        Block([-2.8, 2.4, -3.3], [2.8, 2.7, 3.3]),
    ];
    model(&walls, &[], &[[-2.6, -3.1, 2.6, 3.1, 0.05]])
}

fn shape(meshes: &Meshes) -> BuildingShape {
    building_shape(meshes).unwrap().unwrap()
}

/// The plan of `meshes` with the rectangle and the marks of its shape.
fn plan_of(meshes: &Meshes, options: &PlanOptions) -> Plan {
    let shape = shape(meshes);
    let marks = marks_of(&shape, options.cut);
    Plan::new(meshes, Some(&shape.rect), &marks, options).unwrap()
}

fn svg_of(meshes: &Meshes) -> String {
    plan_of(meshes, &PlanOptions::default()).to_svg()
}

/// The data of the path with this class.
fn path<'a>(svg: &'a str, class: &str) -> &'a str {
    let start = format!("<path class=\"{class}\" d=\"");
    let after = svg.split_once(&start).map_or("", |(_, after)| after);
    after.split('"').next().unwrap_or_default()
}

/// The lines of the path with this class, each (x0, y0, x1, y1) in centimetres.
fn lines(svg: &str, class: &str) -> Vec<[i32; 4]> {
    path(svg, class)
        .split('M')
        .skip(1)
        .map(|line| {
            let n: Vec<i32> = line.split([' ', 'L']).map(|n| n.parse().unwrap()).collect();
            n.try_into().unwrap()
        })
        .collect()
}

/// Whether a wall line runs along the east wall (x near 500) across the middle of the window (y = 0).
fn wall_across_window(svg: &str) -> bool {
    lines(svg, "walls").iter().any(|[x0, y0, x1, y1]| {
        (480..=520).contains(x0) && (480..=520).contains(x1) && *y0.min(y1) < 0 && *y0.max(y1) > 0
    })
}

#[test]
fn the_cut_is_at_its_height() {
    let meshes = house();
    let at = |cut: f64| plan_of(&meshes, &PlanOptions::default().with_cut(cut)).to_svg();

    assert!(!wall_across_window(&at(1.2)));
    assert!(wall_across_window(&at(0.5)));
    assert!(wall_across_window(&at(2.0)));
}

#[test]
fn an_auto_centred_model_has_the_same_plan() {
    let meshes = house();
    let mut centred = meshes.clone();
    let lift = 1.25;
    for mesh in [Some(&mut centred.collision), centred.roadway.as_mut()] {
        for p in &mut mesh.unwrap().positions {
            p[1] -= lift;
        }
    }
    centred.lift = lift;

    assert_eq!(svg_of(&centred), svg_of(&meshes));
}

/// A plan of an empty house with one mark of each kind, all with the same place and size.
fn one_of(kind: MarkKind) -> String {
    let mark = Mark::new((0.0, 0.0), (0.0, -1.0), 1.0, 0.25, kind);
    let empty = Meshes::new(Mesh::default(), None, 0.0);
    let plan = Plan::new(&empty, None, &[mark], &PlanOptions::default()).unwrap();
    plan.to_svg()
}

/// The group of a mark.
fn group<'a>(svg: &'a str, class: &str) -> &'a str {
    let start = format!("<g class=\"{class}\">");
    let after = svg.split_once(&start).unwrap().1;
    after.split_once("</g>").unwrap().0
}

/// The declarations of the style rule with this selector, without colours.
fn form<'a>(svg: &'a str, selector: &str) -> Vec<&'a str> {
    let start = format!("\n{selector} {{ ");
    let Some((_, after)) = svg.split_once(&start) else {
        return Vec::new();
    };
    let rule = after.split_once('}').unwrap().0;
    rule.split(';')
        .map(str::trim)
        .filter(|d| !d.is_empty() && !d.contains('#'))
        .collect()
}

#[test]
fn the_three_marks_differ_in_form() {
    let (door, opening, inner) = (
        one_of(MarkKind::Door),
        one_of(MarkKind::Opening),
        one_of(MarkKind::InnerDoor),
    );
    let (d, o, i) = (
        group(&door, "door"),
        group(&opening, "opening"),
        group(&inner, "inner"),
    );
    // the same bar; an arrow and a height only from outside
    assert_eq!(path(d, "bar"), "M-50 0L50 0");
    assert_eq!(path(o, "bar"), path(d, "bar"));
    assert_eq!(path(i, "bar"), path(d, "bar"));
    assert_eq!(path(d, "arrow"), "M0 0L0 80M0 160L45 80L-45 80Z");
    assert_eq!(path(o, "arrow"), path(d, "arrow"));
    assert!(!i.contains("arrow") && !i.contains("<text"), "{i}");
    assert!(d.contains(">0.25</text>") && o.contains(">0.25</text>"));
    // the inner door has a tick of 0.7 m across the wall at each end of its bar
    assert_eq!(path(i, "tick"), "M-50 -35L-50 35M50 -35L50 35");
    assert!(!d.contains("tick") && !o.contains("tick"));
    assert_eq!(form(&door, ".plan .inner .tick"), ["stroke-width: 1.5px"]);
    // the opening has a broken bar and a hollow head, the inner door a thinner bar
    assert_eq!(form(&door, ".plan .bar"), ["stroke-width: 5px"]);
    assert_eq!(
        form(&door, ".plan .opening .bar"),
        ["stroke-dasharray: 3 2"]
    );
    assert_eq!(form(&door, ".plan .door .bar"), Vec::<&str>::new());
    assert_eq!(form(&door, ".plan .inner .bar"), ["stroke-width: 3px"]);
    assert!(door.contains(".plan .door .arrow { fill: #005fb8; }"));
    assert!(door.contains(".plan .opening .arrow { fill: #fbfdfd; }"));
}

/// The wall lines of the plan of one box from `low` to `high`, stored `lift` under its place.
fn walls_of_box(low: f32, high: f32, lift: f32) -> Vec<[i32; 4]> {
    let block = Block([0.0, low - lift, 0.0], [2.0, high - lift, 1.0]);
    let meshes = Meshes::new(collision(&[block], &[]), None, lift);
    let plan = Plan::new(&meshes, None, &[], &PlanOptions::default()).unwrap();
    lines(&plan.to_svg(), "walls")
}

#[test]
fn what_reaches_the_cut_from_below_is_cut() {
    for k in 0..200_u8 {
        let lift = f32::from(k) * 0.01;
        // the top at the cut: cut
        assert!(!walls_of_box(0.0, 1.2, lift).is_empty(), "lift {lift}");
        // the bottom at the cut: not cut
        let above = walls_of_box(1.2, 2.0, lift);
        assert!(above.is_empty(), "lift {lift}: {above:?}");
    }
}

#[test]
fn a_triangle_with_a_corner_on_the_cut() {
    let walls = |corners: [[f32; 3]; 3]| {
        let mesh = Mesh::new(corners.to_vec(), vec![[0, 1, 2]], Vec::new());
        let meshes = Meshes::new(mesh, None, 0.0);
        let plan = Plan::new(&meshes, None, &[], &PlanOptions::default()).unwrap();
        lines(&plan.to_svg(), "walls")
    };
    let on = [0.0, 1.2, 0.0];
    let none = Vec::<[i32; 4]>::new();
    assert_eq!(walls([on, [1.0, 2.0, 0.0], [0.0, 2.0, 1.0]]), none);
    assert_eq!(walls([on, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]), none);
    // from the corner to the middle of the other side
    let through = walls([on, [2.0, 0.2, 0.0], [2.0, 2.2, 0.0]]);
    assert_eq!(through, [[0, 0, 200, 0]]);
    // lies in the plane of the cut
    assert_eq!(walls([on, [1.0, 1.2, 0.0], [0.0, 1.2, 1.0]]), none);
}

#[test]
fn vertices_without_a_triangle_do_not_count() {
    let meshes = house();
    let mut stray = meshes.clone();
    stray.collision.positions.push([900.0, 0.0, 900.0]);
    stray
        .roadway
        .as_mut()
        .unwrap()
        .positions
        .push([-900.0, 0.0, -900.0]);

    let shape = shape(&meshes);
    let marks = marks_of(&shape, 1.2);
    let svg = |m: &Meshes| {
        let plan = Plan::new(m, Some(&shape.rect), &marks, &PlanOptions::default()).unwrap();
        plan.to_svg()
    };
    assert_eq!(svg(&stray), svg(&meshes));
}

#[test]
fn a_width_must_be_above_zero() {
    let empty = Meshes::new(Mesh::default(), None, 0.0);
    for width in [0.0, -1.0] {
        let mark = Mark::new((0.0, 0.0), (1.0, 0.0), width, 0.0, MarkKind::Door);
        assert!(Plan::new(&empty, None, &[mark], &PlanOptions::default()).is_err());
    }
}

#[test]
fn the_marks_of_a_shape_are_all_drawable() {
    let mut shape = shape(&house());
    let good = marks_of(&shape, 1.2);
    let way = |width| Entrance::new((0.0, 0.0), (1.0, 0.0), width, EntranceKind::Door);
    let mut high = way(1.0);
    high.sill = 1500.0;
    shape
        .entrances
        .extend([way(0.0), way(f64::NAN), way(2000.0), high]);
    shape
        .inner_doors
        .push(InnerDoor::new((0.0, 0.0), (0.0, 0.0), 1.0, 0.0, 2.0));

    assert_eq!(marks_of(&shape, 1.2), good);
}

#[test]
fn layers_can_be_off() {
    let meshes = house();
    let shape = shape(&meshes);
    let marks = marks_of(&shape, 1.2);
    let svg = |options: PlanOptions| {
        Plan::new(&meshes, Some(&shape.rect), &marks, &options)
            .unwrap()
            .to_svg()
    };
    let all = PlanOptions::default;
    let layers: [(&str, PlanOptions); 6] = [
        ("class=\"floor", all().without_floors()),
        ("class=\"edges\"", all().without_edges()),
        ("class=\"walls\"", all().without_walls()),
        ("class=\"rect\"", all().without_rect()),
        ("class=\"zero\"", all().without_zero()),
        ("<g class=", all().without_marks()),
    ];
    let full = svg(all());
    for (element, options) in layers {
        let without = svg(options);
        assert!(full.contains(element), "{element}");
        assert!(!without.contains(element), "{element}");
        // the scale and the frame do not depend on the layers
        assert_eq!(full.lines().next(), without.lines().next(), "{element}");
    }
}

#[test]
fn floors_over_two_metres_are_left_out() {
    let road = |list: &[[f32; 5]]| {
        let meshes = Meshes::new(Mesh::default(), Some(floors(list)), 0.0);
        Plan::new(&meshes, None, &[], &PlanOptions::default())
            .unwrap()
            .to_svg()
    };
    let svg = road(&[
        [0.0, 0.0, 1.0, 1.0, 0.0],
        [2.0, 0.0, 3.0, 1.0, 2.0],
        [4.0, 0.0, 5.0, 1.0, 2.1],
    ]);

    assert!(path(&svg, "floor l0").contains("100 0"), "{svg}");
    assert!(path(&svg, "floor l4").contains("300 0"), "{svg}");
    assert!(!svg.contains("500 0"), "{svg}");
    // higher floors come later, so they cover the lower ones
    assert!(svg.find("floor l0\"") < svg.find("floor l4\""));
}

#[test]
fn marks_of_the_caller_are_all_drawn() {
    let empty = Meshes::new(Mesh::default(), None, 0.0);
    let marks: Vec<Mark> = (0..7_u8)
        .map(|i| {
            let x = 3.0 * f64::from(i);
            Mark::new((x, 0.0), (0.0, 1.0), 1.0, 7.0, MarkKind::Door)
        })
        .collect();
    let plan = Plan::new(&empty, None, &marks, &PlanOptions::default()).unwrap();

    assert_eq!(plan.to_svg().matches("<g class=\"door\">").count(), 7);
    let (low, high) = plan.bounds();
    assert!(low.0 <= -2.5 && high.0 >= 20.5, "{low:?} {high:?}");
}

#[test]
fn the_bounds_have_the_zero_and_the_heights() {
    let empty = Meshes::new(Mesh::default(), None, 0.0);
    let bounds = |marks: &[Mark]| {
        Plan::new(&empty, None, marks, &PlanOptions::default())
            .unwrap()
            .bounds()
    };
    assert_eq!(bounds(&[]), ((-2.5, -2.5), (2.5, 2.5)));
    let far = Mark::new((20.0, 30.0), (1.0, 0.0), 1.0, -0.5, MarkKind::Door);
    let (low, high) = bounds(&[far]);
    assert_eq!(low, (-2.5, -2.5));
    // the height stands 3 m beyond the door and is about 2.3 m wide
    assert!(high.0 >= 24.0, "{high:?}");
}

#[test]
fn an_inner_door_upstairs_has_no_mark() {
    let shape = shape(&house());
    assert_eq!(shape.inner_doors.len(), 1);
    let inner = |cut| {
        let marks = marks_of(&shape, cut);
        marks
            .iter()
            .filter(|m| m.kind == MarkKind::InnerDoor)
            .count()
    };
    assert_eq!(inner(1.2), 1);
    assert_eq!(inner(0.05), 0);
    assert_eq!(inner(2.5), 0);
    // the ways from outside have their marks at any height
    assert_eq!(marks_of(&shape, 2.5).len(), shape.entrances.len());
    assert!(shape.entrances.len() >= 2);
}

#[test]
fn the_same_model_gives_the_same_bytes() {
    let meshes = house();
    let svg = svg_of(&meshes);
    assert_eq!(svg_of(&meshes), svg);
    // the order of the triangles does not change the drawing
    let mut turned = meshes.clone();
    turned.collision.triangles.reverse();
    turned.roadway.as_mut().unwrap().triangles.reverse();
    let options = PlanOptions::default().without_marks();
    let shape = shape(&meshes);
    let of = |m: &Meshes| {
        Plan::new(m, Some(&shape.rect), &[], &options)
            .unwrap()
            .to_svg()
    };
    assert_eq!(of(&turned), of(&meshes));
}

#[test]
fn a_cut_that_is_not_finite_is_an_error() {
    let meshes = house();
    for cut in [f64::NAN, f64::INFINITY] {
        let error = Plan::new(&meshes, None, &[], &PlanOptions::default().with_cut(cut));
        assert!(error.unwrap_err().to_string().contains("cut"));
    }
}

#[test]
fn hostile_values_are_errors() {
    let options = PlanOptions::default();
    let meshes = house();
    let fails = |m: &Meshes, rect: Option<&Rect>, marks: &[Mark]| {
        assert!(Plan::new(m, rect, marks, &options).is_err());
    };
    for bad in [f32::NAN, f32::INFINITY, 1e30] {
        let mut broken = meshes.clone();
        broken.collision.positions[3][0] = bad;
        fails(&broken, None, &[]);
        let mut broken = meshes.clone();
        broken.roadway.as_mut().unwrap().positions[0][1] = bad;
        fails(&broken, None, &[]);
        let mut broken = meshes.clone();
        broken.lift = bad;
        fails(&broken, None, &[]);
    }
    for bad in [f64::NAN, f64::INFINITY, 1e30] {
        fails(
            &meshes,
            Some(&Rect::new((bad, 0.0), (1.0, 0.0), (1.0, 1.0))),
            &[],
        );
        fails(
            &meshes,
            Some(&Rect::new((0.0, 0.0), (1.0, 0.0), (bad, 1.0))),
            &[],
        );
        let good = Mark::new((0.0, 0.0), (1.0, 0.0), 1.0, 0.0, MarkKind::Door);
        for field in 0..4 {
            let mut mark = good.clone();
            match field {
                0 => mark.at.1 = bad,
                1 => mark.dir.0 = bad,
                2 => mark.width = bad,
                _ => mark.sill = bad,
            }
            // a long direction is only a direction
            if !(field == 1 && bad.is_finite()) {
                fails(&meshes, None, &[mark]);
            }
        }
    }
    let flat = Mark::new((0.0, 0.0), (0.0, 0.0), 1.0, 0.0, MarkKind::Door);
    fails(&meshes, None, &[flat]);
    // an index that points past the mesh is passed over
    let mut broken = meshes.clone();
    broken.collision.triangles.push([0, 1, u32::MAX]);
    assert_eq!(svg_of(&broken), svg_of(&meshes));
}

#[test]
fn too_many_lines_are_an_error() {
    let corners = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 1.0]];
    let many = |count| Mesh::new(corners.clone(), vec![[0, 1, 2]; count], Vec::new());
    let options = PlanOptions::default();
    // 2,000,001 lines, in one mesh or in both
    let one = Meshes::new(many(666_667), None, 0.0);
    let both = Meshes::new(many(333_334), Some(many(333_333)), 0.0);
    for meshes in [one, both] {
        let error = Plan::new(&meshes, None, &[], &options).unwrap_err();
        assert!(error.to_string().contains("too many lines"), "{error}");
    }
    let most = Meshes::new(many(666_666), None, 0.0);
    assert!(Plan::new(&most, None, &[], &options).is_ok());
}

#[test]
fn the_snapshot_of_the_house() {
    assert_eq!(svg_of(&house()), include_str!("fixtures/plan/house.svg"));
}

#[test]
fn the_snapshot_of_the_carport() {
    assert_eq!(
        svg_of(&carport()),
        include_str!("fixtures/plan/carport.svg")
    );
}
