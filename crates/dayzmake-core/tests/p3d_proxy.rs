//! The proxies of MLOD models and their frames.

use std::io::{Cursor, ErrorKind};

use dayzmake_core::odol::{MeshLods, Odol, ReadOptions};
use dayzmake_core::p3d::{Face, LOD, P3D, Point, Proxy, ProxyPlacement, Tagg, Vertex};

/// The legs of a triangle with a right angle: 1 to +y and 2 to +z.
const RIGHT: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 2.0]];

/// Adds the points and one face with their selection `name` to `lod`.
#[expect(clippy::unwrap_used, reason = "test helper")]
fn add(lod: &mut LOD, name: &str, points: &[[f32; 3]], faces: &[&[usize]]) {
    let first = lod.points.len();
    let first_face = lod.faces.len();
    for &[x, y, z] in points {
        let mut point = Point::new();
        point.coords = (x, y, z);
        lod.points.push(point);
    }
    for corners in faces {
        let mut face = Face::new();
        for &corner in *corners {
            let mut vertex = Vertex::new();
            vertex.point_index = u32::try_from(first + corner).unwrap();
            face.vertices.push(vertex);
        }
        lod.faces.push(face);
    }
    // The tags that are there already get a byte of 0 for each new point and face.
    for tagg in &mut lod.taggs {
        tagg.data.splice(first..first, vec![0; points.len()]);
        tagg.data.extend(vec![0; faces.len()]);
    }
    let mut data = vec![0; first];
    data.resize(first + points.len(), 1);
    data.resize(data.len() + first_face, 0);
    data.resize(data.len() + faces.len(), 1);
    lod.taggs.push(Tagg::new(1, name, data));
}

/// A LOD with one selection `proxy:a.001`.
fn lod_with(points: &[[f32; 3]], faces: &[&[usize]]) -> LOD {
    let mut lod = LOD::new(1.0);
    add(&mut lod, "proxy:a.001", points, faces);
    lod
}

#[expect(clippy::unwrap_used, reason = "test helper")]
fn proxy_of(points: [[f32; 3]; 3]) -> Proxy {
    lod_with(&points, &[&[0, 1, 2]])
        .proxy("proxy:a.001")
        .unwrap()
}

fn assert_rows(got: [[f32; 3]; 3], want: [[f32; 3]; 3]) {
    for (got_row, want_row) in got.iter().zip(want) {
        for (got_value, want_value) in got_row.iter().zip(want_row) {
            assert!((got_value - want_value).abs() < 1e-3, "{got:?} {want:?}");
        }
    }
}

#[test]
fn the_engine_frame_is_the_one_binarize_writes() {
    let mlod = P3D::read(&mut Cursor::new(include_bytes!(
        "../../../tests/fixtures/bi/binarize/proxy/t22/model.p3d"
    )))
    .unwrap();
    let odol = Odol::read_with(
        &mut Cursor::new(include_bytes!(
            "../../../tests/fixtures/bi/binarize/proxy/model.expected.p3d"
        )),
        &ReadOptions::new().meshes(MeshLods::All),
    )
    .unwrap();
    let written = &odol.lods[0].mesh.as_ref().expect("a mesh").proxies;
    let read = mlod.lods[0].proxies();
    let names: Vec<&str> = read.iter().map(|proxy| proxy.model.as_str()).collect();
    assert_eq!(names, ["t22\\a", "t22\\b", "t22\\c"]);
    assert_eq!(written.len(), read.len());
    for proxy in &read {
        assert_eq!(proxy.index, Some(1));
        assert_eq!(proxy.selection, format!("proxy:{}.001", proxy.model));
        assert!((proxy.size - 0.1).abs() < 1e-3, "{}", proxy.size);
        assert!(!proxy.ambiguous);
        let other = written.iter().find(|o| o.model == proxy.model).unwrap();
        // Row i of the engine frame is column i of the transform.
        let columns = [0, 1, 2].map(|i| [0, 1, 2].map(|row| other.transform[row][i]));
        assert_rows(proxy.engine_frame(), columns);
        for row in 0..3 {
            let place = other.transform[row][3] + odol.bounding_center[row];
            assert!(
                (proxy.position[row] - place).abs() < 1e-3,
                "{}",
                proxy.model
            );
        }
    }
}

#[test]
fn the_order_of_the_corners_does_not_matter() {
    let points = [[1.0, 2.0, 3.0], [1.0, 2.0, 4.0], [3.0, 2.0, 3.0]];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let proxy = lod_with(&points, &[&order]).proxy("proxy:a.001").unwrap();
        assert_eq!(proxy.position, [1.0, 2.0, 3.0], "{order:?}");
        assert_rows(
            proxy.frame,
            [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]],
        );
        assert_rows(
            proxy.engine_frame(),
            [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        );
        assert!((proxy.size - 1.0).abs() < 1e-6, "{}", proxy.size);
        assert!(!proxy.ambiguous);
    }
}

#[test]
fn the_z_axis_is_square_to_y_without_a_right_angle() {
    let proxy = proxy_of([[0.0, -0.5, 2.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0]]);
    assert_eq!(proxy.position, [0.0, 0.0, 0.0]);
    assert_rows(
        proxy.frame,
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    );
}

#[test]
fn an_isosceles_triangle_is_ambiguous() {
    let triangle = |z: f32| [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, z]];
    // The smaller angles are 45/45, 44.6/45.4 and 44/46 degrees.
    assert!(proxy_of(triangle(1.0)).ambiguous);
    assert!(proxy_of(triangle(1.014)).ambiguous);
    assert!(!proxy_of(triangle(1.036)).ambiguous);
}

#[test]
fn the_name_gives_the_model_and_the_number() {
    for (selection, model, index) in [
        ("proxy:\\dz\\x.p3d.012", "\\dz\\x.p3d", Some(12)),
        ("Proxy:a", "a", None),
        ("proxy:a.p3d", "a.p3d", None),
        ("proxy:a.99999999999", "a", None),
    ] {
        let mut lod = LOD::new(1.0);
        add(&mut lod, selection, &RIGHT, &[&[0, 1, 2]]);
        let proxy = lod.proxy(selection).unwrap();
        assert_eq!(proxy.selection, selection);
        assert_eq!(proxy.model, model);
        assert_eq!(proxy.index, index, "{selection}");
    }
}

/// Selections `proxy:a.001` that are not proxies, each with a part of the reason.
#[expect(clippy::indexing_slicing, reason = "test helper")]
fn malformed() -> Vec<(&'static str, LOD)> {
    let [a, b, c] = RIGHT;
    let spare = [1.0, 1.0, 1.0];
    let triangle: &[usize] = &[0, 1, 2];

    let mut four_points = lod_with(&[a, b, c, spare], &[triangle]);
    let mut two_points = lod_with(&RIGHT, &[triangle]);
    two_points.taggs[0].data[2] = 0;
    // As many points as a triangle has, but not its corners.
    let mut other_points = lod_with(&[a, b, c, spare], &[triangle]);
    other_points.taggs[0].data[2] = 0;
    four_points.taggs[0].data[3] = 1;
    let mut no_face = lod_with(&RIGHT, &[triangle]);
    no_face.taggs[0].data[3] = 0;
    let mut short_tag = lod_with(&RIGHT, &[triangle]);
    short_tag.taggs[0].data.pop();
    let mut bad_index = lod_with(&RIGHT, &[triangle]);
    bad_index.faces[0].vertices[2].point_index = 3;

    vec![
        ("triangle", lod_with(&[a, b, c, spare], &[&[0, 1, 2, 3]])),
        ("one face", lod_with(&RIGHT, &[triangle, triangle])),
        ("one face", no_face),
        ("three points", four_points),
        ("three points", two_points),
        ("three points", other_points),
        ("three points", lod_with(&RIGHT, &[&[0, 1, 1]])),
        ("three points", bad_index),
        (
            "finite",
            lod_with(&[a, [f32::NAN, 1.0, 0.0], c], &[triangle]),
        ),
        (
            "finite",
            lod_with(&[a, b, [0.0, 0.0, f32::INFINITY]], &[triangle]),
        ),
        ("area", lod_with(&[a, b, [0.0, 3.0, 0.0]], &[triangle])),
        ("area", lod_with(&[a, a, a], &[triangle])),
        ("wrong size", short_tag),
    ]
}

#[test]
fn a_malformed_proxy_has_a_reason() {
    for (reason, lod) in malformed() {
        let error = lod.proxy("proxy:a.001").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
        let message = error.to_string();
        assert!(message.contains(reason), "{reason}: {message}");
        assert!(message.contains("LOD Resolution 1"), "{message}");
        assert!(message.contains("proxy:a.001"), "{message}");
        assert_eq!(lod.proxies(), [], "{reason}");
    }
}

#[test]
fn a_name_without_a_proxy_is_a_bad_argument() {
    let mut lod = lod_with(&RIGHT, &[&[0, 1, 2]]);
    add(&mut lod, "door", &RIGHT, &[&[0, 1, 2]]);
    add(&mut lod, "proxy:off.001", &RIGHT, &[&[0, 1, 2]]);
    lod.taggs[2].active = 0;
    for name in ["door", "proxy:off.001", "proxy:b\n.001"] {
        let error = lod.proxy(name).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{error}");
        let message = error.to_string();
        assert!(message.contains("LOD Resolution 1"), "{message}");
        assert!(!message.contains('\n'), "{message}");
    }
    assert_eq!(lod.proxies().len(), 1);
}

#[test]
fn proxies_leave_malformed_ones_out() {
    let mut lod = LOD::new(1.0);
    add(&mut lod, "proxy:z.002", &RIGHT, &[&[0, 1, 2]]);
    add(&mut lod, "door", &RIGHT, &[&[0, 1, 2]]);
    add(&mut lod, "proxy:quad.001", &RIGHT, &[&[0, 1, 2, 0]]);
    add(&mut lod, "proxy:a.001", &RIGHT, &[&[0, 1, 2]]);
    let proxies = lod.proxies();
    let names: Vec<&str> = proxies.iter().map(|p| p.selection.as_str()).collect();
    assert_eq!(names, ["proxy:z.002", "proxy:a.001"]);
}

#[test]
fn the_first_selection_of_a_proxy_name_counts() {
    let mut lod = lod_with(&RIGHT, &[&[0, 1, 2]]);
    add(
        &mut lod,
        "proxy:a.001",
        &RIGHT.map(|[x, y, z]| [x + 5.0, y, z]),
        &[&[0, 1, 2]],
    );
    assert_eq!(lod.proxy("proxy:a.001").unwrap().position, [0.0, 0.0, 0.0]);
    // Each selection is a proxy of its own.
    assert_eq!(lod.proxies().len(), 2);
}

#[test]
fn a_size_that_does_not_fit_in_f32_is_an_error() {
    // Every coordinate is finite, but the legs are 6e38 long.
    let lod = lod_with(
        &[[-3e38, -3e38, 0.0], [3e38, -3e38, 0.0], [-3e38, 3e38, 0.0]],
        &[&[0, 1, 2]],
    );
    let error = lod.proxy("proxy:a.001").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    assert!(error.to_string().contains("too large"), "{error}");
    assert_eq!(lod.proxies(), []);
}

/// The placement must be within 1e-5 of the wanted one.
fn assert_placement(got: ProxyPlacement, want: ProxyPlacement) {
    for (got, want) in got.position.iter().zip(want.position) {
        assert!((got - want).abs() < 1e-5, "{got:?} {want:?}");
    }
    for (got, want) in got.frame.iter().flatten().zip(want.frame.iter().flatten()) {
        assert!((got - want).abs() < 1e-5, "{got:?} {want:?}");
    }
    assert!((got.size - want.size).abs() < 1e-5, "{:?}", want.size);
}

#[test]
fn facing_gives_the_engine_frame() {
    // The size is 0.001, as in ProxyPlacement::at.
    assert_placement(
        ProxyPlacement::facing([1.0, 2.0, 3.0], [0.0, 0.0, 5.0], [0.0, 2.0, 0.0]).unwrap(),
        ProxyPlacement::at([1.0, 2.0, 3.0]),
    );
    // x to the right, y up and z forward, in a left-handed system
    assert_placement(
        ProxyPlacement::facing([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]).unwrap(),
        ProxyPlacement::engine(
            [0.0; 3],
            [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        ),
    );
    // up is as near to the given direction as the z axis allows
    assert_placement(
        ProxyPlacement::facing([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0]).unwrap(),
        ProxyPlacement::at([0.0; 3]),
    );
}

#[test]
fn facing_keeps_a_very_small_and_a_very_large_direction() {
    for scale in [1e-30f32, 1e30] {
        assert_placement(
            ProxyPlacement::facing([0.0; 3], [scale, 0.0, 0.0], [0.0, scale, 0.0]).unwrap(),
            ProxyPlacement::engine(
                [0.0; 3],
                [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
            ),
        );
    }
}

#[test]
fn facing_refuses() {
    let at = [1.0, 2.0, 3.0];
    let forward = [0.0, 0.0, 1.0];
    for (forward, up) in [
        ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        (forward, [0.0, 0.0, 0.0]),
        ([f32::INFINITY, 0.0, 0.0], [0.0, 1.0, 0.0]),
        (forward, [0.0, f32::NAN, 0.0]),
        // parallel, opposite and 0.057 and 179.94 degrees
        (forward, forward),
        (forward, [0.0, 0.0, -1.0]),
        (forward, [0.0, 0.001, 1.0]),
        (forward, [0.0, 0.001, -1.0]),
    ] {
        let error = ProxyPlacement::facing(at, forward, up).unwrap_err();
        assert_eq!(
            error.kind(),
            ErrorKind::InvalidInput,
            "{forward:?} {up:?}: {error}"
        );
    }
    // 0.11 and 179.8 degrees are allowed
    for up in [[0.0, 0.002, 1.0], [0.0, 0.0035, -1.0]] {
        ProxyPlacement::facing(at, forward, up).unwrap();
    }
}

#[test]
fn a_placement_of_a_proxy_puts_it_back() {
    let mut lod = lod_with(
        &[[1.0, 2.0, 3.0], [1.0, 2.5, 3.0], [0.9, 2.0, 3.7]],
        &[&[0, 1, 2]],
    );
    let proxy = lod.proxy("proxy:a.001").unwrap();
    assert!(!proxy.ambiguous);
    lod.align_proxy("proxy:a.001", &proxy.placement()).unwrap();
    let back = lod.proxy("proxy:a.001").unwrap();
    assert_eq!(back, proxy);
}
