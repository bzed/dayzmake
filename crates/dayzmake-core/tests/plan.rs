//! Floor plans as SVG, on synthetic models made of boxes.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "helpers of the tests"
)]

use dayzmake_core::building::{
    BuildingShape, Entrance, EntranceKind, InnerDoor, Mesh, Meshes, Rect, Selection, building_shape,
};
use dayzmake_core::plan::{MAX_STOREYS, Mark, MarkKind, Plan, PlanOptions, marks_of};

#[path = "support/house.rs"]
mod support;
use support::{Block, collision, floors, house, model};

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
fn the_plan_of_a_building_has_its_shape_and_marks_at_the_cut() {
    let meshes = house();
    for cut in [1.2, 2.5] {
        let options = PlanOptions::default().with_cut(cut);
        let (plan, found) = Plan::of_building(&meshes, &options).unwrap();
        assert_eq!(plan, plan_of(&meshes, &options), "{cut}");
        assert_eq!(found, Some(shape(&meshes)));
    }
}

#[test]
fn the_plan_of_what_is_no_building_has_no_marks() {
    let low = model(&[Block([0.0, 0.0, 0.0], [4.0, 1.0, 4.0])], &[], &[]);
    let options = PlanOptions::default();
    let (plan, found) = Plan::of_building(&low, &options).unwrap();
    assert_eq!(found, None);
    assert_eq!(plan, Plan::new(&low, None, &[], &options).unwrap());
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
fn a_proxy_triangle_is_no_wall_and_no_floor() {
    // a wall and a floor, both in a `proxy:` selection of the model that stands there
    let proxy = r"proxy:\dz\structures\misc\barrel.p3d";
    let mut walls = collision(&[Block([-0.1, -1.0, -0.1], [6.1, 3.0, 0.1])], &[]);
    for selection in &mut walls.selections {
        selection.name = proxy.to_string();
    }
    let mut road = floors(&[[0.0, 0.2, 6.0, 3.0, 0.1]]);
    road.selections
        .push(Selection::new(proxy, Vec::new(), (0..2).collect()));
    let meshes = Meshes::new(walls, Some(road), 0.0);

    let svg = Plan::new(&meshes, None, &[], &PlanOptions::default())
        .unwrap()
        .to_svg();
    assert!(!svg.contains("class=\"edges\""), "{svg}");
    assert!(!svg.contains("class=\"walls\""), "{svg}");
    assert!(!svg.contains("class=\"floor"), "{svg}");

    // the same model, with the selections named as parts, draws them
    let mut plain = meshes.clone();
    for selection in &mut plain.collision.selections {
        selection.name = "Component01".to_string();
    }
    if let Some(mesh) = &mut plain.roadway {
        for selection in &mut mesh.selections {
            selection.name = "Component01".to_string();
        }
    }
    let drawn = Plan::new(&plain, None, &[], &PlanOptions::default())
        .unwrap()
        .to_svg();
    assert!(drawn.contains("class=\"edges\""), "{drawn}");
    assert!(drawn.contains("class=\"floor"), "{drawn}");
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
fn the_length_of_a_direction_does_not_count() {
    let empty = Meshes::new(Mesh::default(), None, 0.0);
    let svg = |dir| {
        let mark = Mark::new((0.0, 0.0), dir, 1.0, 0.0, MarkKind::Door);
        let plan = Plan::new(&empty, None, &[mark], &PlanOptions::default()).expect("a plan");
        plan.to_svg()
    };
    let wanted = svg((3.0, -4.0));
    for scale in [1e-170, 1e-320, 1e160, 1e300] {
        assert_eq!(svg((3.0 * scale, -4.0 * scale)), wanted, "{scale}");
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

/// The style of the SVG, which the PNG uses too.
#[test]
fn the_style_of_the_svg() {
    let svg = one_of(MarkKind::Door);
    let style = svg.split_once("<style>\n").unwrap().1;
    let style = style.split_once("</style>").unwrap().0;
    assert_eq!(
        style,
        "\
.plan path { fill: none; vector-effect: non-scaling-stroke; }
.plan .ground { fill: #fbfdfd; }
.plan .floor.l0 { fill: #eff3f4; }
.plan .floor.l1 { fill: #e5ecee; }
.plan .floor.l2 { fill: #dbe4e7; }
.plan .floor.l3 { fill: #d1dce0; }
.plan .floor.l4 { fill: #c7d4d9; }
.plan .edges { stroke: #c3ced3; stroke-width: .6px; }
.plan .walls { stroke: #14232b; stroke-width: 1.3px; }
.plan .rect { stroke: #52656f; stroke-width: 1px; stroke-dasharray: 5 4; }
.plan .zero { stroke: #14232b; stroke-width: 1.6px; }
.plan .bar { stroke-width: 5px; }
.plan .arrow { stroke-width: 2px; }
.plan .opening .bar { stroke-dasharray: 3 2; }
.plan .inner .bar { stroke-width: 3px; }
.plan .inner .tick { stroke-width: 1.5px; }
.plan .door .bar, .plan .door .arrow { stroke: #005fb8; }
.plan .door .arrow { fill: #005fb8; }
.plan .opening .bar, .plan .opening .arrow { stroke: #b84a00; }
.plan .opening .arrow { fill: #fbfdfd; }
.plan .inner .bar, .plan .inner .tick { stroke: #14232b; }
.plan text { font: 600 96px sans-serif; text-anchor: middle; paint-order: stroke; stroke: #fbfdfd; stroke-width: 25px; }
.plan .door text { fill: #005fb8; }
.plan .opening text { fill: #b84a00; }
@media (prefers-color-scheme: dark) {
.plan .ground { fill: #263237; }
.plan .floor.l0 { fill: #212b30; }
.plan .floor.l1 { fill: #1c2529; }
.plan .floor.l2 { fill: #171f23; }
.plan .floor.l3 { fill: #12191c; }
.plan .floor.l4 { fill: #0d1316; }
.plan .edges { stroke: #46575f; }
.plan .walls, .plan .zero, .plan .inner .bar, .plan .inner .tick { stroke: #e4ecef; }
.plan .rect { stroke: #a3b4bc; }
.plan .door .bar, .plan .door .arrow { stroke: #6cb8ff; }
.plan .door .arrow, .plan .door text { fill: #6cb8ff; }
.plan .opening .bar, .plan .opening .arrow { stroke: #ffa04d; }
.plan .opening .arrow { fill: #263237; }
.plan text { stroke: #263237; }
.plan .opening text { fill: #ffa04d; }
}
"
    );
}

/// The heights at which to cut the walls of `meshes` to show each of its storeys.
fn storey_cuts(meshes: &Meshes) -> Vec<f64> {
    let shape = building_shape(meshes).unwrap();
    PlanOptions::default().storey_cuts(meshes, shape.as_ref())
}

#[test]
fn the_storeys_of_a_house_come_from_its_floors() {
    // floors at 0.1 m (with the porch), 1.6 m and 2.5 m: the platform is of the ground storey
    assert_eq!(storey_cuts(&house()), [1.3, 3.7]);
}

#[test]
fn a_model_without_floors_has_one_cut() {
    let low = model(&[Block([0.0, 0.0, 0.0], [4.0, 3.0, 4.0])], &[], &[]);
    assert_eq!(storey_cuts(&low), [1.2]);
    // the cut of the options is the cut of a model without a floor
    let at = PlanOptions::default().with_cut(2.5);
    assert_eq!(at.storey_cuts(&low, None), [2.5]);
}

#[test]
fn the_lowest_floor_of_the_shape_counts_without_a_floor_of_its_own() {
    let mut shape = BuildingShape::new(
        Rect::new((0.0, 0.0), (1.0, 0.0), (2.0, 2.0)),
        Vec::new(),
        4.0,
    );
    shape.floor = Some(1.5);
    let low = model(&[Block([0.0, 0.0, 0.0], [4.0, 4.0, 4.0])], &[], &[]);
    assert_eq!(
        PlanOptions::default().storey_cuts(&low, Some(&shape)),
        [2.7]
    );
}

#[test]
fn a_raised_ground_floor_raises_the_first_cut() {
    // a house on a base: floors at 1.5 m and 4.2 m
    let meshes = model(
        &[Block([-2.0, 0.0, -2.0], [2.0, 6.0, 2.0])],
        &[],
        &[[-1.9, -1.9, 1.9, 1.9, 1.5], [-1.9, -1.9, 1.9, 1.9, 4.2]],
    );
    assert_eq!(storey_cuts(&meshes), [2.7, 5.4]);
}

#[test]
fn a_floor_of_the_storey_below_is_no_storey_above() {
    // a mezzanine at 1.6 m over the floor at 0.1 m, as in a barn: one storey, one cut
    let meshes = model(
        &[Block([-2.0, 0.0, -2.0], [2.0, 4.0, 2.0])],
        &[],
        &[[-1.9, -1.9, 1.9, 1.9, 0.1], [-1.9, -1.9, 1.9, 1.9, 1.6]],
    );
    assert_eq!(storey_cuts(&meshes), [1.3]);
}

#[test]
fn a_step_or_a_sill_is_no_floor_of_a_storey() {
    // a step of 0.25 m² at 2.6 m over the floor: no storey of its own
    let meshes = model(
        &[Block([-2.0, 0.0, -2.0], [2.0, 4.0, 2.0])],
        &[],
        &[[-1.9, -1.9, 1.9, 1.9, 0.1], [0.0, 0.0, 0.5, 0.5, 2.6]],
    );
    assert_eq!(storey_cuts(&meshes), [1.3]);
}

#[test]
fn the_same_floor_twice_is_one_storey() {
    let meshes = model(
        &[Block([-2.0, 0.0, -2.0], [2.0, 6.0, 2.0])],
        &[],
        &[
            [-1.9, -1.9, 0.0, 1.9, 0.1],
            [0.0, -1.9, 1.9, 1.9, 0.12],
            [-1.9, -1.9, 1.9, 1.9, 3.0],
        ],
    );
    assert_eq!(storey_cuts(&meshes), [1.3, 4.2]);
}

#[test]
fn most_storeys_of_one_model_are_bounded() {
    let floors: Vec<[f32; 5]> = (0..30_u16)
        .map(|at| {
            let y = f32::from(at) * 3.0;
            [-1.9, -1.9, 1.9, 1.9, y]
        })
        .collect();
    let meshes = model(
        &[Block([-2.0, -1.0, -2.0], [2.0, 100.0, 2.0])],
        &[],
        &floors,
    );
    let cuts = storey_cuts(&meshes);
    assert_eq!(cuts.len(), MAX_STOREYS);
    assert_eq!(cuts.first().copied(), Some(1.2));
}

/// The subpaths of the path with this class.
fn subpaths(svg: &str, class: &str) -> usize {
    path(svg, class).matches('M').count()
}

#[test]
fn the_floors_of_an_upper_storey_are_drawn() {
    let meshes = house();
    let at = |cut: f64| plan_of(&meshes, &PlanOptions::default().with_cut(cut)).to_svg();

    // the ground storey: the floor at 0.1 m and the porch, then the platform at 1.6 m in a darker shade
    let ground = at(1.3);
    assert_eq!(subpaths(&ground, "floor l0"), 4);
    assert_eq!(subpaths(&ground, "floor l3"), 2);

    // the storey over it: only the floor at 2.5 m, in the lightest shade, and no floor of the ground storey
    let upper = at(3.7);
    assert_eq!(subpaths(&upper, "floor l0"), 2);
    assert!(!upper.contains("class=\"floor l3\""), "{upper}");
    // the inner door is under the cut of this storey
    assert!(!upper.contains("class=\"inner\""));
    assert!(ground.contains("class=\"inner\""));
}
